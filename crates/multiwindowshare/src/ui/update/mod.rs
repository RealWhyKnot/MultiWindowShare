mod pages;

use crate::native::{WindowId, wide};
pub use crate::updater::DownloadProgress;
use multiwindowshare_core::updates::{releases::GithubRelease, version::ReleaseVersion};
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Controls::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::{HRESULT, PCWSTR, Result},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateAnswer {
    Later,
    Skip,
    Downloaded(PathBuf),
}

pub type DownloadResult = std::result::Result<PathBuf, Box<dyn std::error::Error + Send + Sync>>;
type Download = Box<dyn FnOnce(DownloadProgress) -> DownloadResult + Send>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Available,
    Downloading,
    Failed,
}

struct Session {
    configurations: [OnceCell<TASKDIALOGCONFIG>; 3],
    pages: pages::Pages,
    current: String,
    link: Vec<u16>,
    stage: Cell<Stage>,
    progress: DownloadProgress,
    download: RefCell<Option<Download>>,
    receiver: RefCell<Option<Receiver<DownloadResult>>>,
    completed: RefCell<Option<PathBuf>>,
}

pub fn show(
    owner: WindowId,
    release: &GithubRelease,
    current: &str,
    download: impl FnOnce(DownloadProgress) -> DownloadResult + Send + 'static,
) -> Result<UpdateAnswer> {
    let version = ReleaseVersion::parse(Some(&release.tag_name))
        .map_or_else(|| "0.0.0.0".to_owned(), |version| version.to_string());
    let current = ReleaseVersion::parse(Some(current))
        .map_or_else(|| "0.0.0.0".to_owned(), |version| version.to_string());
    let session = Box::new(Session {
        configurations: std::array::from_fn(|_| OnceCell::new()),
        pages: pages::Pages::new(owner, &version, &current, &release.html_url),
        current,
        link: wide(&release.html_url),
        stage: Cell::new(Stage::Available),
        progress: DownloadProgress::default(),
        download: RefCell::new(Some(Box::new(download))),
        receiver: RefCell::new(None),
        completed: RefCell::new(None),
    });
    let config = session.configuration(Stage::Available);
    let mut selected = 0;
    // SAFETY: the session and all configuration strings remain live until the modal TaskDialog call returns.
    let result = unsafe { TaskDialogIndirect(config, Some(&mut selected), None, None) };
    session.progress.cancel();
    result?;
    if let Some(path) = session.completed.borrow_mut().take() {
        return Ok(UpdateAnswer::Downloaded(path));
    }
    Ok(if selected == 1001 {
        UpdateAnswer::Skip
    } else {
        UpdateAnswer::Later
    })
}

impl Session {
    fn configuration(&self, stage: Stage) -> &TASKDIALOGCONFIG {
        let index = match stage {
            Stage::Available => 0,
            Stage::Downloading => 1,
            Stage::Failed => 2,
        };
        self.configurations[index].get_or_init(|| {
            let mut config = self.pages.configuration(stage);
            config.pfCallback = Some(callback);
            config.lpCallbackData = std::ptr::from_ref(self).expose_provenance().cast_signed();
            config
        })
    }

    fn navigate(&self, window: HWND, stage: Stage) {
        self.stage.set(stage);
        let config = self.configuration(stage);
        // SAFETY: the boxed session owns this stable configuration and all its strings until the entire dialog closes.
        unsafe {
            SendMessageW(
                window,
                TDM_NAVIGATE_PAGE.0.cast_unsigned(),
                None,
                Some(LPARAM(
                    std::ptr::from_ref(config).expose_provenance().cast_signed(),
                )),
            );
        }
    }

    fn start(&self, window: HWND) {
        let download = self.download.borrow_mut().take();
        let Some(download) = download else {
            return;
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        *self.receiver.borrow_mut() = Some(receiver);
        self.navigate(window, Stage::Downloading);
        let progress = self.progress.clone();
        if let Err(error) = thread::Builder::new()
            .name("update-download".to_owned())
            .spawn(move || {
                let result = download(progress);
                let _ = sender.send(result);
            })
        {
            self.fail(window, &error.to_string());
        }
    }

    fn poll(&self, window: HWND) {
        if self.stage.get() != Stage::Downloading {
            return;
        }
        // SAFETY: progress is a bounded integer and TDM_SET_PROGRESS_BAR_POS has no pointer parameters.
        unsafe {
            SendMessageW(
                window,
                TDM_SET_PROGRESS_BAR_POS.0.cast_unsigned(),
                Some(WPARAM(
                    usize::try_from(self.progress.percent()).unwrap_or(100),
                )),
                None,
            );
        }
        let result = self
            .receiver
            .borrow()
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok());
        match result {
            Some(Ok(path)) => {
                *self.completed.borrow_mut() = Some(path);
                // SAFETY: this closes our own TaskDialog through its semantic button notification, without input injection.
                unsafe {
                    SendMessageW(
                        window,
                        TDM_CLICK_BUTTON.0.cast_unsigned(),
                        Some(WPARAM(2)),
                        None,
                    );
                }
            }
            Some(Err(error)) => self.fail(window, &error.to_string()),
            None => (),
        }
    }

    fn fail(&self, window: HWND, error: &str) {
        self.pages
            .set_failure(&format!("{error}\n\nYou're still on {}.", self.current));
        self.navigate(window, Stage::Failed);
    }
}

unsafe extern "system" fn callback(
    window: HWND,
    notification: u32,
    parameter: WPARAM,
    _: LPARAM,
    reference: isize,
) -> HRESULT {
    // SAFETY: TaskDialog receives the live Session pointer and cannot call this callback after show returns.
    let session =
        unsafe { &*std::ptr::with_exposed_provenance::<Session>(reference.cast_unsigned()) };
    match TASKDIALOG_NOTIFICATIONS(notification.cast_signed()) {
        TDN_BUTTON_CLICKED if parameter.0 == 1000 && session.stage.get() == Stage::Available => {
            session.start(window);
            return S_FALSE;
        }
        TDN_BUTTON_CLICKED => {
            session.progress.cancel();
        }
        TDN_TIMER => session.poll(window),
        TDN_HYPERLINK_CLICKED => {
            // SAFETY: the stored release URL is terminated and live; shell execution is requested only by the dialog's link notification.
            unsafe {
                ShellExecuteW(
                    Some(window),
                    PCWSTR::null(),
                    PCWSTR(session.link.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            }
        }
        TDN_DESTROYED => session.progress.cancel(),
        _ => (),
    }
    S_OK
}
