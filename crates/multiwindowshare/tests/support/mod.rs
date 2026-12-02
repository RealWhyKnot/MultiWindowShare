pub(crate) mod fixtures;
pub(crate) mod metrics;
use multiwindowshare::native::desktop::Desktop;
use std::error::Error;
use windows::Win32::UI::WindowsAndMessaging::*;
pub(crate) type CheckResult<Value = ()> = Result<Value, Box<dyn Error>>;
pub(crate) fn pump() {
    let mut message = MSG::default();
    // SAFETY: PeekMessage initializes each message before dispatch on the window-owning thread.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
    }
}

pub(crate) fn require_private_desktop() -> CheckResult {
    if !Desktop::current_name()?.starts_with("multiwindowshare-test-") {
        return Err("Comparison requires its own desktop.".into());
    }
    Ok(())
}
