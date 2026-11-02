use super::{Scratch, fixtures, metrics};
use multiwindowshare::{
    native::desktop::Desktop,
    preview::Sweep,
    ui::{ControlId, Endpoint},
};
use multiwindowshare_core::process_tree::ProcessId;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::WPARAM,
    UI::{Controls::*, Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
};

fn private_desktop(name: &str) -> Desktop {
    let desktop = Desktop::create(&format!(
        "multiwindowshare-test-test-{name}-{}",
        std::process::id()
    ))
    .expect("each UI test owns a private desktop");
    desktop
        .attach()
        .expect("UI test threads attach before creating any windows");
    desktop
}

#[test]
fn oversized_inputs_preserve_control_layout_and_scroll_two_hundred_windows() {
    let scratch =
        Scratch::new("oversized_inputs_preserve_control_layout_and_scroll_two_hundred_windows");
    let _desktop = private_desktop("oversized");

    let mut window = fixtures::window(scratch.path().join("settings.json"), ProcessId(0)).unwrap();
    let before = metrics::inspect(window.window()).unwrap();
    let mut sources = Vec::with_capacity(200);
    for index in 0..200 {
        sources.push(
            fixtures::Source::new(
                &fixtures::title(index, fixtures::TitleLength::Oversized),
                index,
            )
            .unwrap(),
        );
    }
    fixtures::await_targets(&mut window, 200).unwrap();
    assert!(
        window
            .targets()
            .iter()
            .any(|target| target.title == "X".repeat(300))
    );
    assert!(
        window
            .targets()
            .iter()
            .any(|target| target.title.contains("演示窗口"))
    );
    window.set_endpoints(vec![Endpoint {
        id: "synthetic".to_owned(),
        name: "音声".repeat(5000),
        is_virtual: false,
    }]);
    window.set_version(&format!("v{}", "1234567890".repeat(1000)));
    window.pump();
    let after = metrics::inspect(window.window()).unwrap();
    assert_eq!(before.client, after.client);
    for control in &after.controls {
        if control.role == "PickerHeader" {
            continue;
        }
        let original = before
            .controls
            .iter()
            .find(|original| original.role == control.role)
            .unwrap();
        if control.role == "Update" {
            assert_eq!(
                control.client_rect.left + control.client_rect.width,
                original.client_rect.left + original.client_rect.width
            );
            assert_eq!(control.client_rect.top, original.client_rect.top);
            assert!(
                control.text.ends_with("Check for updates</a>")
                    || control.text.ends_with("Check for updates"),
                "{}",
                control.text
            );
            assert!(control.text.chars().count() < 100);
        } else {
            assert_eq!(
                control.client_rect, original.client_rect,
                "{} moved",
                control.role
            );
        }
        assert!(control.client_rect.left >= 0 && control.client_rect.top >= 0);
        assert!(control.client_rect.left + control.client_rect.width <= after.client.width);
        assert!(control.client_rect.top + control.client_rect.height <= after.client.height);
        assert!(control.font_height.abs() <= control.client_rect.height);
    }
    let picker = window.control(ControlId::Picker);
    // SAFETY: these read-only list-view messages query the test's real control using scalar parameters.
    unsafe {
        assert_eq!(
            SendMessageW(picker.handle(), LVM_GETITEMCOUNT, None, None).0,
            200
        );
        assert_eq!(
            GetWindowLongW(picker.handle(), GWL_STYLE).cast_unsigned() & WS_HSCROLL.0,
            0
        );
        assert_ne!(
            GetWindowLongW(picker.handle(), GWL_STYLE).cast_unsigned() & WS_VSCROLL.0,
            0
        );
        assert_eq!(
            SendMessageW(
                window.control(ControlId::Sink).handle(),
                CB_GETLBTEXTLEN,
                Some(WPARAM(0)),
                None
            )
            .0,
            10000
        );
        SendMessageW(picker.handle(), LVM_ENSUREVISIBLE, Some(WPARAM(199)), None);
        assert!(SendMessageW(picker.handle(), LVM_GETTOPINDEX, None, None).0 > 190);
    }
}

#[test]
fn checked_live_windows_survive_missing_enumeration_and_toggles_work_while_sharing() {
    let scratch = Scratch::new(
        "checked_live_windows_survive_missing_enumeration_and_toggles_work_while_sharing",
    );
    let _desktop = private_desktop("sharing");
    let first_source =
        fixtures::Source::new(&fixtures::title(0, fixtures::TitleLength::Normal), 0).unwrap();
    let second = fixtures::Source::new("Sample window 2", 1).unwrap();

    let mut window = fixtures::window(scratch.path().join("settings.json"), ProcessId(0)).unwrap();
    fixtures::await_targets(&mut window, 2).unwrap();
    let first = first_source.target();
    window.set_checked(first.window, true);
    window.activate_start();
    assert!(window.is_sharing());
    assert_eq!(window.control(ControlId::Start).text(), "Stop");
    // SAFETY: this only queries the enabled state of the test's live update link.
    assert!(!unsafe { IsWindowEnabled(window.control(ControlId::Update).handle()) }.as_bool());
    let second_index = window
        .targets()
        .iter()
        .position(|target| target.window == second.target().window)
        .unwrap();
    window.toggle_row(second_index);
    assert_eq!(window.checked_targets().len(), 2);
    window.reconcile(Sweep {
        windows: Vec::new(),
        thumbnails: HashMap::new(),
    });
    assert_eq!(window.checked_targets().len(), 2);
    drop(second);
    window.reconcile(Sweep {
        windows: Vec::new(),
        thumbnails: HashMap::new(),
    });
    assert_eq!(window.checked_targets(), vec![first]);
    window.toggle_row(0);
    assert_eq!(window.checked_targets(), Vec::new());
    assert!(window.is_sharing());
    window.activate_start();
    assert!(!window.is_sharing());
    assert_eq!(window.control(ControlId::Start).text(), "Start");
    // SAFETY: this only queries the enabled state of the test's live update link.
    assert!(unsafe { IsWindowEnabled(window.control(ControlId::Update).handle()) }.as_bool());
}

#[test]
fn preview_worker_captures_only_synthetic_content_on_its_own_desktop() {
    let _desktop = private_desktop("preview");
    let source = fixtures::Source::new("Sample preview", 0).unwrap();
    let worker = multiwindowshare::preview::PreviewWorker::start(ProcessId(0)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let sweep = loop {
        if let Some(sweep) = worker.poll() {
            break sweep;
        }
        assert!(
            Instant::now() < deadline,
            "preview worker did not publish a sweep"
        );
        super::pump();
    };
    assert_eq!(sweep.windows, vec![source.target()]);
    let thumbnail = sweep.thumbnails.get(&source.target().window).unwrap();
    assert_eq!(thumbnail.pixels.len(), 96 * 54 * 4);
    assert_eq!(sweep.thumbnails.len(), 1);
}
