use super::{Scratch, fixtures, metrics};
use multiwindowshare::{
    native::desktop::Desktop,
    settings::{Settings, SettingsStore},
    ui::{ControlId, MainWindow, ShareStub, WindowOptions},
};
use multiwindowshare_core::process_tree::ProcessId;
use windows::Win32::{
    Foundation::{LPARAM, RECT, WPARAM},
    UI::{Controls::*, HiDpi::AdjustWindowRectExForDpi, WindowsAndMessaging::*},
};

#[test]
fn huge_saved_geometry_falls_back_to_a_usable_window_and_resolution() {
    let scratch = Scratch::new("huge_saved_geometry_falls_back_to_a_usable_window_and_resolution");
    let desktop = Desktop::create(&format!(
        "multiwindowshare-test-geometry-{}",
        std::process::id()
    ))
    .unwrap();
    desktop.attach().unwrap();

    let path = scratch.path().join("settings.json");
    let store = SettingsStore::new(path.clone());
    store
        .save(&Settings {
            main_window_width: i32::MAX,
            main_window_height: i32::MAX,
            canvas_width: i32::MAX,
            canvas_height: i32::MIN,
            ..Settings::default()
        })
        .unwrap();

    let mut window = MainWindow::new(WindowOptions {
        store,
        version: "0.0.0".to_owned(),
        endpoints: Vec::new(),
        excluded_process: ProcessId(0),
        are_previews_enabled: false,
        bounds: None,
        backend: Box::new(ShareStub::default()),
        audio: multiwindowshare::ui::AudioMode::Disabled,
    })
    .unwrap();
    let snapshot = metrics::inspect(window.window()).unwrap();
    assert_eq!((snapshot.client.width, snapshot.client.height), (560, 524));
    assert_eq!(
        (
            window.settings().canvas_width,
            window.settings().canvas_height
        ),
        (1920, 1080)
    );
    // SAFETY: an out-of-range combo selection and its scalar change notification target the private test controls only.
    unsafe {
        SendMessageW(
            window.control(ControlId::Resolution).handle(),
            CB_SETCURSEL,
            Some(WPARAM(usize::MAX)),
            None,
        );
        SendMessageW(
            window.window().handle(),
            WM_COMMAND,
            Some(WPARAM(
                usize::from(ControlId::Resolution.value())
                    | (usize::try_from(CBN_SELCHANGE).unwrap() << 16),
            )),
            None,
        );
    }
    window.pump();
    assert_eq!(
        (
            window.settings().canvas_width,
            window.settings().canvas_height
        ),
        (1920, 1080)
    );
    window.close();
    let saved = SettingsStore::new(path).read().unwrap();
    assert!(saved.main_window_width > 560 && saved.main_window_width < 1000);
    assert!(saved.main_window_height > 524 && saved.main_window_height < 1000);
}

#[test]
fn simulated_dpi_changes_resize_fonts_rows_and_controls_without_clipping() {
    let scratch =
        Scratch::new("simulated_dpi_changes_resize_fonts_rows_and_controls_without_clipping");
    let desktop =
        Desktop::create(&format!("multiwindowshare-test-dpi-{}", std::process::id())).unwrap();
    desktop.attach().unwrap();
    let _source = fixtures::Source::new(&"測定".repeat(150), 0).unwrap();
    let mut window = fixtures::window(scratch.path().join("settings.json"), ProcessId(0)).unwrap();
    fixtures::await_targets(&mut window, 1).unwrap();
    for dpi in [144_u32, 192, 96] {
        let scale = |number| i32::try_from(i64::from(number) * i64::from(dpi) / 96).unwrap();
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: scale(560),
            bottom: scale(524),
        };
        // SAFETY: this supplies a correctly sized DPI-change rectangle to the test window; no monitor or display settings change.
        unsafe {
            AdjustWindowRectExForDpi(
                &mut bounds,
                WS_OVERLAPPEDWINDOW,
                false,
                WINDOW_EX_STYLE(0),
                dpi,
            )
            .unwrap();
            SendMessageW(
                window.window().handle(),
                WM_DPICHANGED,
                Some(WPARAM(usize::try_from(dpi).unwrap() * 65537)),
                Some(LPARAM(
                    std::ptr::from_ref(&bounds)
                        .expose_provenance()
                        .cast_signed(),
                )),
            );
        }
        window.pump();
        let snapshot = metrics::inspect(window.window()).unwrap();
        for control in snapshot
            .controls
            .iter()
            .filter(|control| control.role != "PickerHeader")
        {
            assert!(
                control.client_rect.left >= 0 && control.client_rect.top >= 0,
                "{}",
                control.role
            );
            assert!(
                control.client_rect.left + control.client_rect.width <= snapshot.client.width,
                "{}",
                control.role
            );
            assert!(
                control.client_rect.top + control.client_rect.height <= snapshot.client.height,
                "{}",
                control.role
            );
            assert!(
                control.font_height.abs() <= control.client_rect.height,
                "{}",
                control.role
            );
        }
        let mut row = RECT {
            left: i32::try_from(LVIR_BOUNDS).unwrap(),
            ..RECT::default()
        };
        // SAFETY: LVM_GETITEMRECT synchronously writes the initialized rectangle for row zero of the live test picker.
        unsafe {
            SendMessageW(
                window.control(ControlId::Picker).handle(),
                LVM_GETITEMRECT,
                Some(WPARAM(0)),
                Some(LPARAM(
                    std::ptr::from_mut(&mut row)
                        .expose_provenance()
                        .cast_signed(),
                )),
            );
        }
        assert_eq!(
            row.bottom - row.top,
            (63 * i32::try_from(dpi).unwrap() + 48) / 96
        );
    }
}
