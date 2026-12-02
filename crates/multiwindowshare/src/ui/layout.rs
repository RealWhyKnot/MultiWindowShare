use super::controls::{ControlId, Controls};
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
    let inner_width = (width - px(26)).max(0);
    let picker_height = (height - px(228)).max(0);
    position(controls.get(ControlId::Layout), client);
    position(
        controls.get(ControlId::WindowLabel),
        rectangle(px(13), px(10), inner_width, px(24)),
    );
    position(
        controls.get(ControlId::Picker),
        rectangle(px(13), px(37), inner_width, picker_height),
    );
    position(
        controls.get(ControlId::SinkLabel),
        rectangle(px(13), height - px(188), inner_width, px(24)),
    );
    position(
        controls.get(ControlId::Sink),
        rectangle(px(13), height - px(161), inner_width, px(300)),
    );
    position(
        controls.get(ControlId::Buttons),
        rectangle(px(13), height - px(131), inner_width, px(34)),
    );
    position(
        controls.get(ControlId::Start),
        rectangle(inner_width - px(93), px(3), px(90), px(23)),
    );
    position(
        controls.get(ControlId::Resolution),
        rectangle(inner_width - px(249), px(3), px(150), px(300)),
    );
    let label_width = measure(parent, font, "Stream resolution").cx + px(7);
    position(
        controls.get(ControlId::ResolutionLabel),
        rectangle(
            (inner_width - px(255) - label_width).max(0),
            px(8),
            label_width,
            px(15),
        ),
    );
    position(
        controls.get(ControlId::Status),
        rectangle(px(13), height - px(94), inner_width, px(64)),
    );
    let full = format!(
        "Version {}. Check for updates",
        version.split('+').next().unwrap_or(version)
    );
    let link_width = link_measure(parent, font, &full).min(inner_width);
    position(
        controls.get(ControlId::Update),
        rectangle(
            width - px(16) - link_width,
            height - px(30),
            link_width,
            px(20),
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
                        .map_or(0, |rectangle| (rectangle.right - px(4)).max(0)),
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
            measure(window, font, text).cx + 10
        },
        |size| size.cx,
    )
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
