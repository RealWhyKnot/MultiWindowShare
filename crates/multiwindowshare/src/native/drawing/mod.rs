mod link;
mod scale;

pub(crate) use link::{measure_link, paint_link};
pub(crate) use scale::thumbnail;

use windows::{
    Win32::{Foundation::E_FAIL, Graphics::GdiPlus::*},
    core::{Error, Result},
};

thread_local! {
    static SESSION: Result<Session> = Session::new();
}

struct Session(usize);

impl Session {
    fn new() -> Result<Self> {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0;
        // SAFETY: startup receives initialized input and a live token output; this thread owns the returned session.
        check(unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) })?;
        Ok(Self(token))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: all drawing objects are local to completed calls on this thread and have already been freed.
        unsafe {
            GdiplusShutdown(self.0);
        }
    }
}

fn initialize() -> Result<()> {
    SESSION.with(|session| session.as_ref().map(|_| ()).map_err(Clone::clone))
}

fn check(status: Status) -> Result<()> {
    if status == Status(0) {
        Result::Ok(())
    } else {
        Err(Error::from_hresult(E_FAIL))
    }
}

#[derive(Default)]
struct Drawing {
    graphics: *mut GpGraphics,
    bitmap: *mut GpBitmap,
    font: *mut GpFont,
    underline: *mut GpFont,
    brush: *mut GpSolidFill,
    format: *mut GpStringFormat,
    regions: [*mut GpRegion; 2],
}

impl Drop for Drawing {
    fn drop(&mut self) {
        // SAFETY: every non-null pointer is uniquely owned by this drawing and no GDI+ call still borrows it.
        unsafe {
            if !self.graphics.is_null() {
                GdipDeleteGraphics(self.graphics);
            }
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap.cast());
            }
            if !self.font.is_null() {
                GdipDeleteFont(self.font);
            }
            if !self.underline.is_null() {
                GdipDeleteFont(self.underline);
            }
            if !self.brush.is_null() {
                GdipDeleteBrush(self.brush.cast());
            }
            if !self.format.is_null() {
                GdipDeleteStringFormat(self.format);
            }
            for region in self.regions {
                if !region.is_null() {
                    GdipDeleteRegion(region);
                }
            }
        }
    }
}

use std::result::Result::Ok;
