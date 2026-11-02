use super::{
    Scratch,
    dialog_tests::{CloseDialog, button, dialog},
    fixtures,
};
use multiwindowshare::{
    native::desktop::Desktop,
    ui::update::{self, UpdateAnswer},
};
use multiwindowshare_core::{process_tree::ProcessId, updates::releases::GithubRelease};
use std::{path::PathBuf, sync::mpsc, time::Duration};

#[test]
fn cancelling_the_real_download_page_signals_the_worker() {
    let scratch = Scratch::new("cancelling_the_real_download_page_signals_the_worker");
    let _serial = super::dialog_tests::dialog_guard();
    let name = format!("multiwindowshare-test-dialog-cancel-{}", std::process::id());
    let desktop = Desktop::create(&name).unwrap();
    desktop.attach().unwrap();

    let window = fixtures::window(
        scratch.path().join("settings.json"),
        ProcessId(std::process::id()),
    )
    .unwrap();
    let (progress_sender, progress_receiver) = mpsc::sync_channel(1);
    let (finish_sender, finish_receiver) = mpsc::sync_channel(1);
    let (stopped_sender, stopped_receiver) = mpsc::sync_channel(1);
    let driver = std::thread::spawn(move || {
        let desktop = Desktop::open(&name).expect("the test owns this desktop");
        desktop
            .attach()
            .expect("the driver attaches before creating windows");
        let dialog = dialog();
        let _close = CloseDialog(dialog);
        button(dialog, 1000);
        let progress: update::DownloadProgress = progress_receiver
            .recv_timeout(Duration::from_secs(8))
            .expect("the download publishes its cancellation token");
        button(dialog, 2);
        finish_sender
            .send(())
            .expect("the fixture worker waits for cancellation");
        assert!(progress.is_cancelled());
    });
    let release = GithubRelease {
        tag_name: "v2026.11.2.1".to_owned(),
        ..GithubRelease::default()
    };
    let answer = update::show(window.window(), &release, "v2026.11.1.1", move |progress| {
        progress_sender
            .send(progress.clone())
            .expect("the driver observes the token");
        finish_receiver
            .recv_timeout(Duration::from_secs(8))
            .expect("the driver closes the dialog");
        stopped_sender
            .send(progress.is_cancelled())
            .expect("the test observes the worker exit");
        Err("Cancelled".into())
    })
    .unwrap();
    driver.join().unwrap();
    assert!(
        stopped_receiver
            .recv_timeout(Duration::from_secs(8))
            .unwrap()
    );
    assert_eq!(answer, UpdateAnswer::Later);
}

#[test]
fn completed_download_returns_its_path_and_closes_the_dialog() {
    let scratch = Scratch::new("completed_download_returns_its_path_and_closes_the_dialog");
    let _serial = super::dialog_tests::dialog_guard();
    let name = format!(
        "multiwindowshare-test-dialog-success-{}",
        std::process::id()
    );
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
            .expect("the driver attaches before creating windows");
        let dialog = dialog();
        button(dialog, 1000);
    });
    let release = GithubRelease {
        tag_name: "v2026.11.2.1".to_owned(),
        ..GithubRelease::default()
    };
    let answer = update::show(window.window(), &release, "v2026.11.1.1", |progress| {
        progress.set_percent(u32::MAX);
        Ok(PathBuf::from("synthetic-update.zip"))
    })
    .unwrap();
    driver.join().unwrap();
    assert_eq!(
        answer,
        UpdateAnswer::Downloaded(PathBuf::from("synthetic-update.zip"))
    );
}

#[test]
fn queued_update_waits_for_stop_and_persists_skip() {
    let scratch = Scratch::new("queued_update_waits_for_stop_and_persists_skip");
    let _serial = super::dialog_tests::dialog_guard();
    let name = format!("multiwindowshare-test-dialog-queued-{}", std::process::id());
    let desktop = Desktop::create(&name).unwrap();
    desktop.attach().unwrap();
    let source = fixtures::Source::new("Sample sharing window", 0).unwrap();

    let path = scratch.path().join("settings.json");
    let mut window = fixtures::window(path.clone(), ProcessId(0)).unwrap();
    fixtures::await_targets(&mut window, 1).unwrap();
    window.set_checked(source.target().window, true);
    window.activate_start();
    window.queue_update(
        GithubRelease {
            tag_name: "v2026.11.2.1".to_owned(),
            ..GithubRelease::default()
        },
        |_| panic!("skip must not start a download"),
    );
    // SAFETY: this sends the existing timer's scalar notification to our private test window without user input.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            window.window().handle(),
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER,
            None,
            None,
        );
    }
    window.pump();
    assert!(window.is_sharing());
    assert_eq!(window.settings().skipped_update, None);
    let driver = std::thread::spawn(move || {
        let desktop = Desktop::open(&name).expect("the test owns this desktop");
        desktop
            .attach()
            .expect("the driver attaches before creating windows");
        let dialog = dialog();
        let _close = CloseDialog(dialog);
        button(dialog, 1001);
    });
    window.activate_start();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while window.settings().skipped_update.is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "the pending update was not offered"
        );
        window.wait_for_messages(20);
    }
    driver.join().unwrap();
    assert_eq!(
        multiwindowshare::settings::SettingsStore::new(path)
            .read()
            .unwrap()
            .skipped_update
            .as_deref(),
        Some("v2026.11.2.1")
    );
}
