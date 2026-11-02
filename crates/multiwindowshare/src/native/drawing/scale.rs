use super::{Drawing, check, initialize};
use crate::{
    native::graphics::Surface,
    preview::{HEIGHT, Thumbnail, WIDTH},
};
use num_traits::ToPrimitive;
use windows::{
    Win32::{Foundation::COLORREF, Graphics::GdiPlus::*},
    core::Result,
};

pub(crate) fn thumbnail(source: &Surface, width: i32, height: i32) -> Result<Thumbnail> {
    initialize()?;
    let mut pixels = source.pixels();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let destination = Surface::new(WIDTH, HEIGHT)?;
    destination.clear(COLORREF(0));
    let mut drawing = Drawing::default();
    let scale = (f64::from(WIDTH) / f64::from(width)).min(f64::from(HEIGHT) / f64::from(height));
    let scaled_width = (f64::from(width) * scale).to_i32().unwrap_or(1).max(1);
    let scaled_height = (f64::from(height) * scale).to_i32().unwrap_or(1).max(1);
    // SAFETY: the pixel allocation outlives the borrowed bitmap; both source and destination rectangles fit their surfaces.
    unsafe {
        check(GdipCreateBitmapFromScan0(
            source.width(),
            source.height(),
            source.width() * 4,
            0x0026_200a,
            Some(pixels.as_ptr()),
            &mut drawing.bitmap,
        ))?;
        check(GdipCreateFromHDC(destination.dc(), &mut drawing.graphics))?;
        check(GdipSetInterpolationMode(
            drawing.graphics,
            InterpolationModeHighQualityBilinear,
        ))?;
        check(GdipDrawImageRectRectI(
            drawing.graphics,
            drawing.bitmap.cast(),
            (WIDTH - scaled_width) / 2,
            (HEIGHT - scaled_height) / 2,
            scaled_width,
            scaled_height,
            0,
            0,
            width,
            height,
            UnitPixel,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
        ))?;
    }
    drop(drawing);
    Ok(Thumbnail {
        pixels: destination.pixels(),
    })
}

use std::result::Result::Ok;
