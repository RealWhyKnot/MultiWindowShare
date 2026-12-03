use super::{
    controls::{ControlId, Controls},
    tokens,
};
use crate::native::{WindowId, wide};
use windows::Win32::{
    Foundation::{RECT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

pub(super) fn pixels(value: i32, dpi: u32) -> i32 {
    i32::try_from((i64::from(value) * i64::from(dpi) + 48) / 96).unwrap_or(i32::MAX)
}

pub(super) fn position(window: WindowId, rectangle: RECT) {
    // SAFETY: this positions a live child without changing activation or z-order.
    unsafe {
        if let Err(error) = SetWindowPos(
            window.handle(),
            None,
            rectangle.left,
            rectangle.top,
            (rectangle.right - rectangle.left).max(0),
            (rectangle.bottom - rectangle.top).max(0),
            SWP_NOACTIVATE | SWP_NOZORDER,
        ) {
            tracing::debug!(%error, "Could not position control");
        }
    }
}

fn rectangle(left: i32, top: i32, width: i32, height: i32) -> RECT {
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

pub(super) fn arrange(parent: WindowId, controls: Controls, dpi: u32, font: HFONT, version: &str) {
    let Ok(client) = parent.client_rect() else {
        return;
    };
    let width = client.right;
    let height = client.bottom;
    let px = |value| pixels(value, dpi);
    let inner_width = (width - px(tokens::WINDOW_MARGIN * 2)).max(0);
    let picker_height = (height - px(tokens::PICKER_RESERVED_HEIGHT)).max(0);
    let start_right_offset = tokens::START_BUTTON_WIDTH + tokens::START_BUTTON_RIGHT_INSET;
    let resolution_right_offset =
        start_right_offset + tokens::CONTROL_GAP + tokens::RESOLUTION_COMBO_WIDTH;
    let resolution_label_right_offset = resolution_right_offset + tokens::CONTROL_GAP;
    position(controls.get(ControlId::Layout), client);
    position(
        controls.get(ControlId::WindowLabel),
        rectangle(
            px(tokens::WINDOW_MARGIN),
            px(tokens::WINDOW_LABEL_TOP),
            inner_width,
            px(tokens::LABEL_HEIGHT),
        ),
    );
    position(
        controls.get(ControlId::Picker),
        rectangle(
            px(tokens::WINDOW_MARGIN),
            px(tokens::PICKER_TOP),
            inner_width,
            picker_height,
        ),
    );
    position(
        controls.get(ControlId::SinkLabel),
        rectangle(
            px(tokens::WINDOW_MARGIN),
            height - px(tokens::SINK_LABEL_BOTTOM_OFFSET),
            inner_width,
            px(tokens::LABEL_HEIGHT),
        ),
    );
    position(
        controls.get(ControlId::Sink),
        rectangle(
            px(tokens::WINDOW_MARGIN),
            height - px(tokens::SINK_BOTTOM_OFFSET),
            inner_width,
            px(tokens::COMBO_DROPDOWN_HEIGHT),
        ),
    );
    position(
        controls.get(ControlId::Buttons),
        rectangle(
            px(tokens::WINDOW_MARGIN),
            height - px(tokens::BUTTONS_BOTTOM_OFFSET),
            inner_width,
            px(tokens::BUTTONS_ROW_HEIGHT),
        ),
    );
    position(
        controls.get(ControlId::Start),
        rectangle(
            inner_width - px(start_right_offset),
            px(tokens::START_BUTTON_TOP),
            px(tokens::START_BUTTON_WIDTH),
            px(tokens::START_BUTTON_HEIGHT),
        ),
    );
    position(
        controls.get(ControlId::Resolution),
        rectangle(
            inner_width - px(resolution_right_offset),
            px(tokens::RESOLUTION_COMBO_TOP),
            px(tokens::RESOLUTION_COMBO_WIDTH),
            px(tokens::COMBO_DROPDOWN_HEIGHT),
        ),
    );
    let label_width =
        measure(parent, font, "Stream resolution").cx + px(tokens::RESOLUTION_LABEL_PADDING);
    position(
        controls.get(ControlId::ResolutionLabel),
        rectangle(
            (inner_width - px(resolution_label_right_offset) - label_width).max(0),
            px(tokens::RESOLUTION_LABEL_TOP),
            label_width,
            px(tokens::RESOLUTION_LABEL_HEIGHT),
        ),
    );
    position(
        controls.get(ControlId::Status),
        rectangle(
            px(tokens::WINDOW_MARGIN),
            height - px(tokens::STATUS_BOTTOM_OFFSET),
            inner_width,
            px(tokens::STATUS_HEIGHT),
        ),
    );
    let full = format!(
        "Version {}. Check for updates",
        version.split('+').next().unwrap_or(version)
    );
    let link_width = link_measure(parent, font, &full).min(inner_width);
    position(
        controls.get(ControlId::Update),
        rectangle(
            width - px(tokens::UPDATE_LINK_RIGHT_INSET) - link_width,
            height - px(tokens::UPDATE_LINK_BOTTOM_OFFSET),
            link_width,
            px(tokens::UPDATE_LINK_HEIGHT),
        ),
    );
    let prefix = fit_version(parent, font, version, link_width);
    let text = format!("{}<a>Check for updates</a>", xml_text(&prefix));
    if let Err(error) = controls.get(ControlId::Update).set_text(&text) {
        tracing::debug!(%error, "Could not set update link");
    }
    // SAFETY: the list-view message carries only an integer column width and no pointers.
    unsafe {
        SendMessageW(
            controls.get(ControlId::Picker).handle(),
            windows::Win32::UI::Controls::LVM_SETCOLUMNWIDTH,
            None,
            Some(windows::Win32::Foundation::LPARAM(
                isize::try_from(
                    controls
                        .get(ControlId::Picker)
                        .client_rect()
                        .map_or(0, |rectangle| {
                            (rectangle.right - px(tokens::PICKER_COLUMN_INSET)).max(0)
                        }),
                )
                .unwrap_or_default(),
            )),
        );
    }
}

pub(super) fn measure(window: WindowId, font: HFONT, text: &str) -> SIZE {
    let text = wide(text);
    let mut size = SIZE::default();
    // SAFETY: the borrowed window DC and selected font are restored before release; text excludes its terminator.
    unsafe {
        let dc = GetDC(Some(window.handle()));
        let previous = SelectObject(dc, font.into());
        let _ = GetTextExtentPoint32W(dc, &text[..text.len() - 1], &mut size);
        SelectObject(dc, previous);
        ReleaseDC(Some(window.handle()), dc);
    }
    size
}

fn fit_version(window: WindowId, font: HFONT, version: &str, available: i32) -> String {
    let mut prefix = format!("Version {}. ", version.split('+').next().unwrap_or(version));
    if link_measure(window, font, &format!("{prefix}Check for updates")) <= available {
        return prefix;
    }
    let characters: Vec<_> = prefix.char_indices().map(|(index, _)| index).collect();
    let mut low = 0;
    let mut high = characters.len();
    while low < high {
        let middle = (low + high).div_ceil(2);
        let length = characters.get(middle).copied().unwrap_or(prefix.len());
        let candidate = format!("{}... ", &prefix[..length]);
        if link_measure(window, font, &format!("{candidate}Check for updates")) <= available {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    prefix.truncate(characters.get(low).copied().unwrap_or(prefix.len()));
    prefix.push_str("... ");
    prefix
}

fn link_measure(window: WindowId, font: HFONT, text: &str) -> i32 {
    crate::native::drawing::measure_link(window, font, text).map_or_else(
        |error| {
            tracing::debug!(%error, "Could not measure update link");
            measure(window, font, text).cx + tokens::LINK_MEASURE_FALLBACK_PADDING
        },
        |size| size.cx,
    )
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
