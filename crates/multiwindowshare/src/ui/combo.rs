use crate::native::WindowId;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::*,
        UI::{
            Controls::*,
            Input::KeyboardAndMouse::IsWindowEnabled,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

pub(super) fn install(window: WindowId) -> Result<()> {
    // SAFETY: the static subclass has no borrowed state and is automatically removed with its owned combo HWND.
    unsafe { SetWindowSubclass(window.handle(), Some(procedure), 1, 0).ok() }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    value: LPARAM,
    _id: usize,
    _reference: usize,
) -> LRESULT {
    // SAFETY: paint messages supply a live control/DC, and the local BeginPaint/EndPaint pair owns its paint cycle.
    unsafe {
        if message == WM_PAINT || message == WM_PRINTCLIENT {
            let mut paint = PAINTSTRUCT::default();
            let dc = if message == WM_PAINT {
                BeginPaint(window, &mut paint)
            } else {
                HDC(std::ptr::with_exposed_provenance_mut(parameter.0))
            };
            let saved = SaveDC(dc);
            let result = DefSubclassProc(
                window,
                WM_PRINTCLIENT,
                WPARAM(dc.0.expose_provenance()),
                value,
            );
            let _ = RestoreDC(dc, saved);
            paint_ellipsis(WindowId::from_handle(window), dc);
            if message == WM_PAINT {
                let _ = EndPaint(window, &paint);
            }
            return result;
        }
        DefSubclassProc(window, message, parameter, value)
    }
}

fn paint_ellipsis(window: WindowId, dc: HDC) {
    let text = window.text();
    let mut combo = COMBOBOXINFO {
        cbSize: u32::try_from(size_of::<COMBOBOXINFO>()).unwrap_or_default(),
        ..Default::default()
    };
    // SAFETY: font and combo metrics are borrowed from the live control; painting is clipped to its selection area and DC state is restored.
    unsafe {
        if GetComboBoxInfo(window.handle(), &mut combo).is_err() {
            return;
        }
        let font = SendMessageW(window.handle(), WM_GETFONT, None, None);
        let font = HFONT(std::ptr::with_exposed_provenance_mut(
            font.0.cast_unsigned(),
        ));
        let available = combo.rcItem.right - combo.rcItem.left;
        if super::layout::measure(window, font, &text).cx <= available {
            return;
        }
        let theme = OpenThemeData(Some(window.handle()), w!("COMBOBOX"));
        if theme.is_invalid() {
            return;
        }
        let state = if IsWindowEnabled(window.handle()).as_bool() {
            CBRO_NORMAL
        } else {
            CBRO_DISABLED
        };
        let rectangle = window.client_rect().unwrap_or_default();
        let saved = SaveDC(dc);
        IntersectClipRect(
            dc,
            combo.rcItem.left,
            combo.rcItem.top,
            combo.rcItem.right,
            combo.rcItem.bottom,
        );
        let _ = DrawThemeBackground(
            theme,
            dc,
            CP_READONLY.0,
            state.0,
            &rectangle,
            Some(&combo.rcItem),
        );
        let previous = SelectObject(dc, font.into());
        let mut text = crate::native::wide(&text);
        let length = text.len() - 1;
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(
            dc,
            windows::Win32::Foundation::COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
        );
        let mut bounds = combo.rcItem;
        bounds.left += 1;
        DrawTextW(
            dc,
            &mut text[..length],
            &mut bounds,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, previous);
        let _ = RestoreDC(dc, saved);
        let _ = CloseThemeData(theme);
    }
}
