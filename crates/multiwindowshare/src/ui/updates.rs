use super::ControlId;
use super::{
    MainWindow,
    update::{self, DownloadProgress, DownloadResult, UpdateAnswer},
};
use crate::updater::{Application, Launch, UpdateError, Updater};
use multiwindowshare_core::updates::releases::GithubRelease;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

#[derive(Default)]
pub(super) struct UpdateState {
    updater: Option<Updater>,
    receiver: Option<Receiver<Result<Option<GithubRelease>, UpdateError>>>,
    is_manual: bool,
    pub(super) relaunch: Option<Launch>,
}

pub(super) struct PendingUpdate {
    release: GithubRelease,
    download: Box<dyn FnOnce(DownloadProgress) -> DownloadResult + Send>,
}

impl MainWindow {
    pub fn enable_updates(&mut self, updater: Updater) {
        self.updates.updater = Some(updater);
        self.start_update_check(false);
    }

    fn start_update_check(&mut self, is_manual: bool) {
        if self.updates.receiver.is_some() {
            return;
        }
        let Some(updater) = self.updates.updater.clone() else {
            return;
        };
        let (sender, receiver) = mpsc::sync_channel(1);
        let skipped = if is_manual {
            None
        } else {
            self.settings.skipped_update.clone()
        };
        let should_check = is_manual || self.settings.is_update_check_enabled;
        match thread::Builder::new()
            .name("update-check".to_owned())
            .spawn(move || {
                if !is_manual {
                    updater.cleanup();
                }
                let result = if should_check {
                    updater.find(skipped.as_deref())
                } else {
                    Ok(None)
                };
                let _ = sender.send(result);
            }) {
            Ok(_) => {
                self.updates.receiver = Some(receiver);
                self.updates.is_manual = is_manual;
                self.enable_update_link(false);
            }
            Err(error) => {
                tracing::debug!(%error, "Could not start update check");
                if is_manual {
                    self.message_style(
                        &format!("Could not check for updates: {error}"),
                        windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
                    );
                }
            }
        }
    }

    pub(super) fn poll_updates(&mut self) {
        if self.is_sharing {
            return;
        }
        let Some(result) = self
            .updates
            .receiver
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        else {
            return;
        };
        self.updates.receiver = None;
        self.enable_update_link(!self.is_sharing);
        match result {
            Ok(Some(release)) => {
                let updater = self
                    .updates
                    .updater
                    .clone()
                    .expect("the check owns an updater");
                let download = release.clone();
                self.queue_update(release, move |progress| {
                    updater.download(&download, &progress).map_err(Into::into)
                });
            }
            Ok(None) => {
                if self.updates.is_manual {
                    self.message(&format!(
                        "You have the latest version, {}.",
                        multiwindowshare_core::updates::version::ReleaseVersion::parse(Some(
                            &self.host.version.borrow()
                        ))
                        .expect("manual checks require a release version")
                    ));
                }
            }
            Err(error) => {
                if self.updates.is_manual {
                    self.message_style(
                        &format!("Could not check for updates: {error}"),
                        windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
                    );
                } else {
                    tracing::debug!(%error, "Could not check for updates");
                }
            }
        }
    }

    fn enable_update_link(&self, is_enabled: bool) {
        // SAFETY: the control belongs to this live window and is changed only on its UI thread.
        unsafe {
            let _ = EnableWindow(self.control(ControlId::Update).handle(), is_enabled);
        }
    }

    pub(super) fn check_for_updates(&mut self) {
        if self.is_sharing || self.updates.receiver.is_some() {
            return;
        }
        if self
            .updates
            .updater
            .as_ref()
            .is_none_or(|updater| !updater.can_check())
        {
            self.message("This is a development build, so it doesn't update itself.");
            return;
        }
        self.start_update_check(true);
    }
    pub fn queue_update(
        &mut self,
        release: GithubRelease,
        download: impl FnOnce(DownloadProgress) -> DownloadResult + Send + 'static,
    ) {
        self.pending_update = Some(PendingUpdate {
            release,
            download: Box::new(download),
        });
    }

    pub fn take_downloaded_update(&mut self) -> Option<PathBuf> {
        self.downloaded_update.take()
    }

    pub(super) fn offer_update(&mut self) {
        if self.is_sharing || self.is_closed() {
            return;
        }
        let Some(pending) = self.pending_update.take() else {
            return;
        };
        let current = self.host.version.borrow().clone();
        match update::show(self.window, &pending.release, &current, pending.download) {
            Ok(UpdateAnswer::Skip) => {
                self.settings.skipped_update = Some(pending.release.tag_name);
                self.save_settings();
            }
            Ok(UpdateAnswer::Downloaded(path)) => self.apply_update(path),
            Ok(UpdateAnswer::Later) => (),
            Err(error) => self.message_style(
                &format!("Could not check for updates: {error}"),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
            ),
        }
    }

    fn apply_update(&mut self, path: PathBuf) {
        let Some(updater) = &self.updates.updater else {
            self.downloaded_update = Some(path);
            return;
        };
        let result = updater.apply(&path).and_then(|application| {
            match application {
                Application::Setup(launch) => launch.start()?,
                Application::Portable(launch) => self.updates.relaunch = Some(launch),
            }
            Ok(())
        });
        match result {
            Ok(()) => self.close(),
            Err(error) => self.message_style(
                &format!("Could not install the update: {error}"),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
            ),
        }
    }
}
