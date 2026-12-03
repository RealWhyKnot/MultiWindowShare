use super::{controls::ControlId, tokens, window::Host};
use crate::native::{graphics::bitmap_info, wide};
use windows::{
    Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::Gdi::*,
        UI::Controls::*,
    },
    core::w,
};

pub(super) fn subclass_link(window: crate::native::WindowId) -> windows::core::Result<()> {
    // SAFETY: the subclass is a static function with no borrowed reference data and Windows removes it with the HWND.
    unsafe {
        windows::Win32::UI::Shell::SetWindowSubclass(window.handle(), Some(link_procedure), 1, 0)
            .ok()
    }
}

unsafe extern "system" fn link_procedure(
    window: windows::Win32::Foundation::HWND,
    message: u32,
    parameter: windows::Win32::Foundation::WPARAM,
    value: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _reference: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{
        Foundation::LRESULT,
        UI::{Shell::DefSubclassProc, WindowsAndMessaging::*},
    };
    let window_id = crate::native::WindowId::from_handle(window);
    // SAFETY: Windows supplies a live HWND and painting DC; BeginPaint is paired with EndPaint on the same thread.
    unsafe {
        if message == WM_PAINT || message == WM_PRINTCLIENT {
            let mut paint = PAINTSTRUCT::default();
            let dc = if message == WM_PAINT {
                BeginPaint(window, &mut paint)
            } else {
                HDC(std::ptr::with_exposed_provenance_mut(parameter.0))
            };
            if let Err(error) = crate::native::drawing::paint_link(window_id, dc) {
                tracing::debug!(%error, "Could not draw update link");
            }
            if message == WM_PAINT {
                let _ = EndPaint(window, &paint);
            }
            return LRESULT(0);
        }
        DefSubclassProc(window, message, parameter, value)
    }
}

pub(super) fn draw(host: &Host, item: &DRAWITEMSTRUCT) {
    // SAFETY: the drawing DC and font are live; the previous selected object is restored after drawing.
    let previous = unsafe { SelectObject(item.hDC, host.font.get().into()) };
    draw_control(host, item);
    // SAFETY: previous was selected in this DC immediately before drawing and remains live.
    unsafe {
        SelectObject(item.hDC, previous);
    }
}

pub(super) fn draw_button(host: &Host, item: &NMCUSTOMDRAW) {
    let window = crate::native::WindowId::from_handle(item.hdr.hwndFrom);
    let mut rectangle = item.rc;
    let state = if item.uItemState.0 & CDIS_SELECTED.0 != 0 {
        PBS_PRESSED
    } else if item.uItemState.0 & CDIS_HOT.0 != 0 {
        PBS_HOT
    } else if item.uItemState.0 & CDIS_DISABLED.0 != 0 {
        PBS_DISABLED
    } else {
        PBS_NORMAL
    };
    // SAFETY: the custom-draw DC, font and button rectangle are borrowed for this synchronous notification.
    unsafe {
        let previous = SelectObject(item.hdc, host.font.get().into());
        let theme = OpenThemeData(Some(item.hdr.hwndFrom), w!("BUTTON"));
        if !theme.is_invalid() {
            let _ =
                DrawThemeBackground(theme, item.hdc, BP_PUSHBUTTON.0, state.0, &rectangle, None);
            let _ = CloseThemeData(theme);
        }
        rectangle.left += tokens::BUTTON_TEXT_LEFT_PADDING;
        rectangle.right -= tokens::BUTTON_TEXT_RIGHT_PADDING;
        draw_text(
            item.hdc,
            &window.text(),
            rectangle,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            tokens::TEXT_COLOR,
        );
        if item.uItemState.0 & CDIS_FOCUS.0 != 0 {
            let focus = RECT {
                left: item.rc.left + tokens::BUTTON_FOCUS_INSET,
                top: item.rc.top + tokens::BUTTON_FOCUS_INSET,
                right: item.rc.right - tokens::BUTTON_FOCUS_INSET,
                bottom: item.rc.bottom - tokens::BUTTON_FOCUS_INSET,
            };
            let _ = DrawFocusRect(item.hdc, &focus);
        }
        SelectObject(item.hdc, previous);
    }
}

fn draw_control(host: &Host, item: &DRAWITEMSTRUCT) {
    if item.CtlID == u32::from(ControlId::Picker.value()) {
        draw_row(host, item);
    } else if [
        ControlId::Status,
        ControlId::WindowLabel,
        ControlId::SinkLabel,
        ControlId::ResolutionLabel,
    ]
    .iter()
    .any(|id| item.CtlID == u32::from(id.value()))
    {
        let text = crate::native::WindowId::from_handle(item.hwndItem).text();
        let mut rectangle = item.rcItem;
        rectangle.left += super::layout::pixels(tokens::LABEL_TEXT_LEFT_PADDING, host.dpi.get());
        rectangle.right -= super::layout::pixels(tokens::LABEL_TEXT_RIGHT_PADDING, host.dpi.get());
        fill(item.hDC, item.rcItem, COLOR_BTNFACE);
        draw_text(
            item.hDC,
            &text,
            rectangle,
            DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
            tokens::TEXT_COLOR,
        );
    } else {
        let names = if item.CtlID == u32::from(ControlId::Sink.value()) {
            &host.endpoint_names
        } else {
            &host.resolution_names
        };
        let Ok(names) = names.try_borrow() else {
            return;
        };
        let index = usize::try_from(item.itemID).unwrap_or(usize::MAX);
        if let Some(text) = names.get(index) {
            let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
            fill(
                item.hDC,
                item.rcItem,
                if selected {
                    COLOR_HIGHLIGHT
                } else {
                    COLOR_WINDOW
                },
            );
            let mut rectangle = item.rcItem;
            rectangle.left += tokens::COMBO_ITEM_TEXT_PADDING;
            rectangle.right -= tokens::COMBO_ITEM_TEXT_PADDING;
            // SAFETY: system colors are scalar values and do not borrow external state.
            let color = unsafe {
                GetSysColor(if selected {
                    COLOR_HIGHLIGHTTEXT
                } else {
                    COLOR_WINDOWTEXT
                })
            };
            draw_text(
                item.hDC,
                text,
                rectangle,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                COLORREF(color),
            );
        }
    }
}

fn draw_row(host: &Host, item: &DRAWITEMSTRUCT) {
    let Ok(picker) = host.picker.try_borrow() else {
        return;
    };
    let Some(picker) = picker.as_ref() else {
        return;
    };
    let Some(row) = picker
        .rows
        .get(usize::try_from(item.itemID).unwrap_or(usize::MAX))
    else {
        return;
    };
    let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
    fill(
        item.hDC,
        item.rcItem,
        if selected {
            COLOR_HIGHLIGHT
        } else {
            COLOR_WINDOW
        },
    );
    let bounds = item.rcItem;
    let px = |value| super::layout::pixels(value, host.dpi.get());
    let checkbox_top =
        bounds.top + (bounds.bottom - bounds.top - px(tokens::ROW_CHECKBOX_SIZE)) / 2;
    let checkbox = RECT {
        left: bounds.left + px(tokens::ROW_CHECKBOX_LEFT),
        top: checkbox_top,
        right: bounds.left + px(tokens::ROW_CHECKBOX_LEFT + tokens::ROW_CHECKBOX_SIZE),
        bottom: checkbox_top + px(tokens::ROW_CHECKBOX_SIZE),
    };
    // SAFETY: the borrowed row DC and checkbox rectangle are live; the temporary theme handle is closed after drawing.
    unsafe {
        let theme = OpenThemeData(Some(item.hwndItem), w!("BUTTON"));
        if !theme.is_invalid() {
            let state = if row.is_checked {
                CBS_CHECKEDNORMAL
            } else {
                CBS_UNCHECKEDNORMAL
            };
            let _ = DrawThemeBackground(theme, item.hDC, BP_CHECKBOX.0, state.0, &checkbox, None);
            let _ = CloseThemeData(theme);
        } else {
            let mut checkbox = checkbox;
            let state = if row.is_checked {
                DFCS_BUTTONCHECK | DFCS_CHECKED
            } else {
                DFCS_BUTTONCHECK
            };
            let _ = DrawFrameControl(item.hDC, &mut checkbox, DFC_BUTTON, state);
        }
        let thumbnail_top =
            bounds.top + (bounds.bottom - bounds.top - px(tokens::ROW_THUMBNAIL_HEIGHT)) / 2;
        let thumbnail = RECT {
            left: bounds.left + px(tokens::ROW_THUMBNAIL_LEFT),
            top: thumbnail_top,
            right: bounds.left + px(tokens::ROW_THUMBNAIL_LEFT + tokens::ROW_THUMBNAIL_WIDTH),
            bottom: thumbnail_top + px(tokens::ROW_THUMBNAIL_HEIGHT),
        };
        if let Some(image) = &row.thumbnail {
            let info = bitmap_info(tokens::ROW_THUMBNAIL_WIDTH, tokens::ROW_THUMBNAIL_HEIGHT);
            StretchDIBits(
                item.hDC,
                thumbnail.left,
                thumbnail.top,
                px(tokens::ROW_THUMBNAIL_WIDTH),
                px(tokens::ROW_THUMBNAIL_HEIGHT),
                0,
                0,
                tokens::ROW_THUMBNAIL_WIDTH,
                tokens::ROW_THUMBNAIL_HEIGHT,
                Some(image.pixels.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        } else {
            FillRect(item.hDC, &thumbnail, GetSysColorBrush(COLOR_BTNSHADOW));
        }
        let text = RECT {
            left: thumbnail.right + px(tokens::ROW_TEXT_GAP),
            top: bounds.top,
            right: bounds.right - px(tokens::ROW_TEXT_RIGHT_PADDING),
            bottom: bounds.bottom,
        };
        let color = COLORREF(GetSysColor(if selected {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_WINDOWTEXT
        }));
        draw_text(
            item.hDC,
            &row.target.title,
            text,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            color,
        );
    }
}

fn fill(dc: HDC, rectangle: RECT, color: SYS_COLOR_INDEX) {
    // SAFETY: rectangle is live and the system-owned brush is only borrowed for painting.
    unsafe {
        FillRect(dc, &rectangle, GetSysColorBrush(color));
    }
}

fn draw_text(dc: HDC, text: &str, mut rectangle: RECT, flags: DRAW_TEXT_FORMAT, color: COLORREF) {
    let mut text = wide(text);
    // SAFETY: the mutable UTF-16 buffer and rectangle live through DrawTextW; DC state is restored before returning.
    unsafe {
        let old_color = SetTextColor(dc, color);
        let old_mode = SetBkMode(dc, TRANSPARENT);
        let length = text.len() - 1;
        DrawTextW(dc, &mut text[..length], &mut rectangle, flags);
        SetBkMode(dc, BACKGROUND_MODE(old_mode.cast_unsigned()));
        SetTextColor(dc, old_color);
    }
}
