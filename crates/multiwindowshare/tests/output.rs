use multiwindowshare::{native::desktop::Desktop, video::OutputWindow};
use multiwindowshare_core::grid_layout::SourceSize;
use windows::Win32::{
    Foundation::{E_INVALIDARG, LPARAM, RECT, WPARAM},
    UI::WindowsAndMessaging::*,
};

#[test]
fn output_stays_off_screen_without_rejected_styles_and_refuses_minimize_or_reposition() {
    let desktop = Desktop::create(&format!(
        "multiwindowshare-test-output-{}",
        std::process::id()
    ))
    .unwrap();
    desktop.attach().unwrap();
    let output = OutputWindow::new(SourceSize::new(1280, 720)).unwrap();
    let window = output.window();
    // SAFETY: all style queries and semantic messages target this test's privately owned off-screen window.
    unsafe {
        assert_eq!(
            GetWindowLongW(window.handle(), GWL_EXSTYLE).cast_unsigned()
                & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT).0,
            0
        );
        assert_ne!(
            GetWindowLongW(window.handle(), GWL_STYLE).cast_unsigned() & WS_POPUP.0,
            0
        );
        assert!(GetWindow(window.handle(), GW_OWNER).is_err());
        assert_ne!(GetForegroundWindow(), window.handle());
        SetWindowPos(
            window.handle(),
            None,
            0,
            0,
            100,
            100,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
        .unwrap();
        SendMessageW(
            window.handle(),
            WM_DISPLAYCHANGE,
            Some(WPARAM(32)),
            Some(LPARAM(0)),
        );
        SendMessageW(
            window.handle(),
            WM_SYSCOMMAND,
            Some(WPARAM(usize::try_from(SC_MINIMIZE).unwrap())),
            None,
        );
        let mut rectangle = RECT::default();
        GetWindowRect(window.handle(), &mut rectangle).unwrap();
        assert!(
            rectangle.left
                > GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN)
        );
        assert_eq!(
            (
                rectangle.right - rectangle.left,
                rectangle.bottom - rectangle.top
            ),
            (1280, 720)
        );
        assert!(!IsIconic(window.handle()).as_bool());
    }
    output.set_canvas(SourceSize::new(640, 480));
    let client = window.client_rect().unwrap();
    assert_eq!((client.right, client.bottom), (640, 480));
    output.set_canvas(SourceSize::new(i32::MAX, i32::MIN));
    assert_eq!(output.canvas(), SourceSize::new(640, 480));
    drop(output);
    // SAFETY: this only queries the validity of the handle after the owning window has been destroyed.
    assert!(!unsafe { IsWindow(Some(window.handle())).as_bool() });
}

#[test]
fn output_rejects_invalid_dimensions_before_creating_a_window() {
    for size in [
        SourceSize::new(0, 0),
        SourceSize::new(-1, 720),
        SourceSize::new(i32::MAX, 1080),
    ] {
        let result = OutputWindow::new(size);
        assert!(matches!(result, Err(error) if error.code() == E_INVALIDARG));
    }
}
