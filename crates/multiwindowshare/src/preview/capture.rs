use super::{HEIGHT, Thumbnail, WIDTH};
use crate::native::{WindowId, graphics::Surface};
use windows::Win32::{
    Foundation::{COLORREF, LPARAM, RECT, WPARAM},
    Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
    UI::WindowsAndMessaging::*,
};

pub(super) fn snapshot(window: WindowId, scratch: &mut Option<Surface>) -> Option<Thumbnail> {
    let mut rectangle = RECT::default();
    // SAFETY: window is only queried and rectangle is a valid output buffer.
    unsafe {
        if IsIconic(window.handle()).as_bool()
            || IsHungAppWindow(window.handle()).as_bool()
            || GetWindowRect(window.handle(), &mut rectangle).is_err()
        {
            return None;
        }
    }
    let width = rectangle.right.checked_sub(rectangle.left)?;
    let height = rectangle.bottom.checked_sub(rectangle.top)?;
    if width <= 0 || height <= 0 || width > 8192 || height > 8192 {
        return None;
    }
    if scratch
        .as_ref()
        .is_none_or(|surface| surface.width() < width || surface.height() < height)
    {
        let size = scratch.as_ref().map_or((width, height), |surface| {
            (width.max(surface.width()), height.max(surface.height()))
        });
        *scratch = Surface::new(size.0, size.1).ok();
    }
    let scratch = scratch.as_ref()?;
    scratch.clear(COLORREF(0));
    // SAFETY: both the target HWND and the owned, selected scratch DC are live during synchronous painting.
    if !unsafe { PrintWindow(window.handle(), scratch.dc(), PRINT_WINDOW_FLAGS(2)).as_bool() } {
        return None;
    }
    crate::native::drawing::thumbnail(scratch, width, height).ok()
}

pub(super) fn icon(window: WindowId) -> Option<Thumbnail> {
    let mut result = 0;
    // SAFETY: the timeout output is writable; icon handles are borrowed and never destroyed here.
    let icon = unsafe {
        SendMessageTimeoutW(
            window.handle(),
            WM_GETICON,
            WPARAM(2),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut result),
        );
        if result == 0 {
            result = GetClassLongPtrW(window.handle(), GCLP_HICON);
        }
        HICON(std::ptr::with_exposed_provenance_mut(result))
    };
    if icon.is_invalid() {
        return None;
    }
    let thumbnail = Surface::new(WIDTH, HEIGHT).ok()?;
    thumbnail.clear(COLORREF(0x0020_2020));
    // SAFETY: the borrowed icon is drawn into the live thumbnail DC without transferring ownership.
    unsafe {
        DrawIconEx(
            thumbnail.dc(),
            (WIDTH - 32) / 2,
            (HEIGHT - 32) / 2,
            icon,
            32,
            32,
            0,
            None,
            DI_NORMAL,
        )
        .ok()?;
    }
    Some(Thumbnail {
        pixels: thumbnail.pixels(),
    })
}
