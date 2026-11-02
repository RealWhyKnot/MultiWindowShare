use super::{Drawing, check, initialize};
use crate::native::{WindowId, wide};
use num_traits::ToPrimitive;
use windows::{
    Win32::{
        Foundation::WPARAM,
        Graphics::{Gdi::*, GdiPlus::*},
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::{SendMessageW, WM_GETFONT},
        },
    },
    core::{PCWSTR, Result},
};

pub(crate) fn paint_link(window: WindowId, dc: HDC) -> Result<()> {
    initialize()?;
    let text = window.text();
    let (prefix, suffix) = text.split_once("<a>").unwrap_or((&text, ""));
    let text = wide(&format!("{prefix}{}", suffix.trim_end_matches("</a>")));
    let length = i32::try_from(text.len() - 1).unwrap_or(i32::MAX);
    let bounds = window.client_rect()?;
    let layout = RectF {
        X: 0.0,
        Y: 0.0,
        Width: bounds.right.to_f32().unwrap_or_default(),
        Height: bounds.bottom.to_f32().unwrap_or_default(),
    };
    let mut drawing = Drawing::default();
    let mut font = LOGFONTW::default();
    // SAFETY: the HWND/DC belong to the current paint; all GDI+ objects and buffers stay live until drawing completes.
    unsafe {
        FillRect(dc, &bounds, GetSysColorBrush(COLOR_BTNFACE));
        let handle = SendMessageW(window.handle(), WM_GETFONT, Some(WPARAM(0)), None);
        GetObjectW(
            HGDIOBJ(std::ptr::with_exposed_provenance_mut(
                handle.0.cast_unsigned(),
            )),
            i32::try_from(size_of::<LOGFONTW>()).unwrap_or_default(),
            Some(std::ptr::from_mut(&mut font).cast()),
        );
        check(GdipCreateFromHDC(dc, &mut drawing.graphics))?;
        check(GdipCreateFontFromLogfontW(dc, &font, &mut drawing.font))?;
        font.lfUnderline = 1;
        check(GdipCreateFontFromLogfontW(
            dc,
            &font,
            &mut drawing.underline,
        ))?;
        check(GdipCreateStringFormat(
            StringFormatFlagsNoWrap.0,
            0,
            &mut drawing.format,
        ))?;
        let ranges = [
            CharacterRange {
                First: i32::try_from(prefix.encode_utf16().count()).unwrap_or(length),
                Length: 17,
            },
            CharacterRange {
                First: 0,
                Length: length,
            },
        ];
        check(GdipSetStringFormatMeasurableCharacterRanges(
            drawing.format,
            2,
            ranges.as_ptr(),
        ))?;
        for region in &mut drawing.regions {
            check(GdipCreateRegion(region))?;
        }
        check(GdipMeasureCharacterRanges(
            drawing.graphics,
            PCWSTR(text.as_ptr()),
            length,
            drawing.underline,
            &layout,
            drawing.format,
            2,
            drawing.regions.as_mut_ptr(),
        ))?;
        let is_enabled = IsWindowEnabled(window.handle()).as_bool();
        check(GdipCreateSolidFill(
            if is_enabled { 0xff00_0000 } else { 0xff6d_6d6d },
            &mut drawing.brush,
        ))?;
        check(GdipSetClipRegion(
            drawing.graphics,
            drawing.regions[1],
            CombineModeReplace,
        ))?;
        if is_enabled {
            check(GdipSetClipRegion(
                drawing.graphics,
                drawing.regions[0],
                CombineModeExclude,
            ))?;
        }
        check(GdipDrawString(
            drawing.graphics,
            PCWSTR(text.as_ptr()),
            length,
            drawing.font,
            &layout,
            drawing.format,
            drawing.brush.cast(),
        ))?;
        if is_enabled {
            check(GdipSetClipRegion(
                drawing.graphics,
                drawing.regions[0],
                CombineModeReplace,
            ))?;
            check(GdipSetSolidFillColor(drawing.brush, 0xff00_00ff))?;
            check(GdipDrawString(
                drawing.graphics,
                PCWSTR(text.as_ptr()),
                length,
                drawing.underline,
                &layout,
                drawing.format,
                drawing.brush.cast(),
            ))?;
        }
    }
    Ok(())
}

pub(crate) fn measure_link(
    window: WindowId,
    font: HFONT,
    text: &str,
) -> Result<windows::Win32::Foundation::SIZE> {
    initialize()?;
    // SAFETY: the borrowed window DC is released after every success or error; the selected font is inspected without changing ownership.
    unsafe {
        let dc = GetDC(Some(window.handle()));
        let result = measure(dc, font, text);
        ReleaseDC(Some(window.handle()), dc);
        result
    }
}

fn measure(dc: HDC, font: HFONT, text: &str) -> Result<windows::Win32::Foundation::SIZE> {
    let mut drawing = Drawing::default();
    let text = wide(text);
    let mut description = LOGFONTW::default();
    let mut measured = RectF::default();
    // SAFETY: the live DC/font and terminated UTF-16 buffer outlive GDI+ measurement; all created objects are owned by drawing.
    unsafe {
        GetObjectW(
            font.into(),
            i32::try_from(size_of::<LOGFONTW>()).unwrap_or_default(),
            Some(std::ptr::from_mut(&mut description).cast()),
        );
        check(GdipCreateFromHDC(dc, &mut drawing.graphics))?;
        check(GdipCreateFontFromLogfontW(
            dc,
            &description,
            &mut drawing.font,
        ))?;
        check(GdipCreateStringFormat(
            StringFormatFlagsNoWrap.0,
            0,
            &mut drawing.format,
        ))?;
        check(GdipMeasureString(
            drawing.graphics,
            PCWSTR(text.as_ptr()),
            i32::try_from(text.len() - 1).unwrap_or(i32::MAX),
            drawing.font,
            &RectF::default(),
            drawing.format,
            &mut measured,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ))?;
    }
    Ok(windows::Win32::Foundation::SIZE {
        cx: measured.Width.floor().to_i32().unwrap_or(i32::MAX),
        cy: measured.Height.ceil().to_i32().unwrap_or(i32::MAX),
    })
}

use std::result::Result::Ok;
