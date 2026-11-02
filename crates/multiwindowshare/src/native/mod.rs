pub mod desktop;
pub(crate) mod drawing;
pub mod enumeration;
pub mod graphics;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetWindowTextW,
        },
    },
    core::PCWSTR,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowId(usize);

impl WindowId {
    pub fn from_handle(handle: HWND) -> Self {
        Self(handle.0.expose_provenance())
    }
    pub fn handle(self) -> HWND {
        HWND(std::ptr::with_exposed_provenance_mut(self.0))
    }
    pub fn value(self) -> usize {
        self.0
    }

    pub fn text(self) -> String {
        // SAFETY: the buffer is writable for its declared length and the HWND is only queried.
        unsafe {
            let length = usize::try_from(GetWindowTextLengthW(self.handle())).unwrap_or_default();
            let mut buffer = vec![0; length.saturating_add(1).min(65536)];
            let copied = GetWindowTextW(self.handle(), &mut buffer);
            let length = usize::try_from(copied)
                .unwrap_or_default()
                .min(buffer.len());
            let length = buffer[..length]
                .iter()
                .position(|&character| character == 0)
                .unwrap_or(length);
            String::from_utf16_lossy(&buffer[..length])
        }
    }

    pub fn set_text(self, value: &str) -> windows::core::Result<()> {
        let value = wide(value);
        // SAFETY: value is terminated and remains alive throughout the synchronous call.
        unsafe { SetWindowTextW(self.handle(), PCWSTR(value.as_ptr())) }
    }

    pub fn client_rect(self) -> windows::core::Result<RECT> {
        let mut rectangle = RECT::default();
        // SAFETY: rectangle is a live writable output and Windows validates the HWND.
        unsafe {
            GetClientRect(self.handle(), &mut rectangle)?;
        }
        Ok(rectangle)
    }
}

pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub(crate) fn send(window: WindowId, message: u32, parameter: usize, value: isize) -> isize {
    // SAFETY: callers use scalar messages; pointer-bearing messages use dedicated scoped wrappers.
    unsafe {
        SendMessageW(
            window.handle(),
            message,
            Some(WPARAM(parameter)),
            Some(LPARAM(value)),
        )
        .0
    }
}
