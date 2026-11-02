use super::{Scratch, fixtures, metrics};
use multiwindowshare::{
    native::{WindowId, desktop::Desktop},
    ui::update::{self, UpdateAnswer},
};
use multiwindowshare_core::{process_tree::ProcessId, updates::releases::GithubRelease};
use std::{
    sync::mpsc,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

static TASK_DIALOG_DESKTOP: Mutex<()> = Mutex::new(());

pub(super) fn dialog_guard() -> MutexGuard<'static, ()> {
    TASK_DIALOG_DESKTOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
use windows::{
    Win32::{
        Foundation::WPARAM,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub(super) struct CloseDialog(pub WindowId);

impl Drop for CloseDialog {
    fn drop(&mut self) {
        // SAFETY: this guard only requests closure of its private test dialog; it never targets the user's desktop.
        unsafe {
            if IsWindow(Some(self.0.handle())).as_bool() {
                for id in [1002, 2, 8] {
                    let _ = PostMessageW(
                        Some(self.0.handle()),
                        TDM_CLICK_BUTTON.0.cast_unsigned(),
                        WPARAM(id),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
        }
    }
}

pub(super) fn dialog() -> WindowId {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        // SAFETY: FindWindowW only searches the calling thread's private desktop for this synthetic test dialog.
        if let Ok(window) = unsafe { FindWindowW(w!("#32770"), w!("MultiWindowShare")) } {
            let window = WindowId::from_handle(window);
            if is_visible(window) {
                return window;
            }
        }
        assert!(Instant::now() < deadline, "task dialog was not created");
        super::pump();
    }
}

fn is_visible(window: WindowId) -> bool {
    // SAFETY: this only queries whether the isolated task dialog has completed creation and become visible.
    unsafe { IsWindowVisible(window.handle()).as_bool() }
}

pub(super) fn button(window: WindowId, id: usize) {
    // SAFETY: this semantic task-dialog message targets only the private test dialog; it never injects mouse or keyboard input.
    unsafe {
        SendMessageW(
            window.handle(),
            TDM_CLICK_BUTTON.0.cast_unsigned(),
            Some(WPARAM(id)),
            None,
        );
    }
}

#[test]
fn update_dialog_shows_real_buttons_and_preserves_skip_choice() {
    let scratch = Scratch::new("update_dialog_shows_real_buttons_and_preserves_skip_choice");
    let _serial = dialog_guard();
    let name = format!("multiwindowshare-test-dialog-skip-{}", std::process::id());
    let desktop = Desktop::create(&name).unwrap();
    desktop.attach().unwrap();
    let window = fixtures::window(
        scratch.path().join("settings.json"),
        ProcessId(std::process::id()),
    )
    .unwrap();
    let driver = std::thread::spawn(move || {
        let desktop = Desktop::open(&name).expect("the test owns this desktop");
        desktop
            .attach()
            .expect("the driver has no windows before attaching");
        let dialog = dialog();
        let _close = CloseDialog(dialog);
        let snapshot = metrics::inspect(dialog).expect("the task dialog owns real controls");
        let names =
            super::accessibility::names(dialog).expect("the dialog exposes accessible text");
        button(dialog, 1001);
        for expected in [
            "Update now",
            "Skip this version",
            "Later",
            "Version 2026.11.2.1 is available",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}: {names:?}"
            );
        }
        assert!(
            snapshot
                .controls
                .iter()
                .any(|control| control.text == "Update now")
        );
    });
    let release = GithubRelease {
        tag_name: "v2026.11.2.1".to_owned(),
        html_url: "https://example.invalid/release".to_owned(),
        ..GithubRelease::default()
    };
    let answer = update::show(window.window(), &release, "v2026.11.1.1", |_| {
        panic!("skip must not start a download")
    })
    .unwrap();
    driver.join().unwrap();
    assert_eq!(answer, UpdateAnswer::Skip);
}

#[test]
fn update_dialog_navigates_to_download_then_failure_without_closing_early() {
    let scratch =
        Scratch::new("update_dialog_navigates_to_download_then_failure_without_closing_early");
    let _serial = dialog_guard();
    let name = format!("multiwindowshare-test-dialog-fail-{}", std::process::id());
    let desktop = Desktop::create(&name).unwrap();
    desktop.attach().unwrap();

    let window = fixtures::window(
        scratch.path().join("settings.json"),
        ProcessId(std::process::id()),
    )
    .unwrap();
    let (permit, receiver) = mpsc::sync_channel(1);
    let driver = std::thread::spawn(move || {
        let desktop = Desktop::open(&name).expect("the test owns this desktop");
        desktop
            .attach()
            .expect("the driver has no windows before attaching");
        let dialog = dialog();
        let _close = CloseDialog(dialog);
        button(dialog, 1000);
        let snapshot = metrics::inspect(dialog).expect("downloading retains the dialog");
        permit
            .send(())
            .expect("download is waiting for its fixture result");
        let deadline = Instant::now() + Duration::from_secs(8);
        let failed = loop {
            let snapshot = match metrics::inspect(dialog) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    assert!(
                        Instant::now() < deadline,
                        "failure page did not settle: {error}"
                    );
                    super::pump();
                    continue;
                }
            };
            if snapshot
                .controls
                .iter()
                .any(|control| control.text.replace('&', "") == "Close")
            {
                break snapshot;
            }
            if Instant::now() >= deadline {
                button(dialog, 2);
                panic!("failure page did not arrive");
            }
            super::pump();
        };
        let names =
            super::accessibility::names(dialog).expect("the failure page exposes accessible text");
        button(dialog, 8);
        assert!(
            snapshot
                .controls
                .iter()
                .any(|control| control.class == "msctls_progress32")
        );
        assert!(
            failed
                .controls
                .iter()
                .any(|control| control.text.replace('&', "") == "Close")
        );
        assert!(
            names
                .iter()
                .any(|name| name == "The update didn't download")
        );
        assert!(
            names
                .iter()
                .any(|name| name == "Synthetic download failure\n\nYou're still on 2026.11.1.1."),
            "{names:?}"
        );
    });
    let release = GithubRelease {
        tag_name: "v2026.11.2.1".to_owned(),
        ..GithubRelease::default()
    };
    let answer = update::show(window.window(), &release, "v2026.11.1.1", move |progress| {
        progress.set_percent(50);
        receiver
            .recv_timeout(Duration::from_secs(8))
            .expect("the driver releases the fixture download");
        Err("Synthetic download failure".into())
    })
    .unwrap();
    driver.join().unwrap();
    assert_eq!(answer, UpdateAnswer::Later);
}
