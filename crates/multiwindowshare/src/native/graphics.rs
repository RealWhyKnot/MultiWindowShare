use super::wide;
use windows::{
    Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::Gdi::*,
    },
    core::{Error, PCWSTR, Result},
};

pub struct Font {
    handle: HFONT,
}

impl Font {
    pub fn new(dpi: u32) -> Result<Self> {
        let height = -i32::try_from((dpi * 9 + 36) / 72).unwrap_or(12);
        let face = wide("Segoe UI");
        // SAFETY: the terminated font face is live and CreateFontW returns an owned GDI font.
        let handle = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                u32::from(DEFAULT_PITCH.0),
                PCWSTR(face.as_ptr()),
            )
        };
        if handle.is_invalid() {
            Err(Error::from_thread())
        } else {
            Ok(Self { handle })
        }
    }
    pub fn handle(&self) -> HFONT {
        self.handle
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: this font is owned and its controls and drawing selections are released before drop.
        unsafe {
            let _ = DeleteObject(self.handle.into());
        }
    }
}

pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        if width <= 0 || height <= 0 || width > 8192 || height > 8192 {
            return Err(Error::from_hresult(
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        let info = bitmap_info(width, height);
        let mut bits = std::ptr::null_mut();
        // SAFETY: the DIB descriptor is initialized; both new GDI objects are owned and cleaned up on failure.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Error::from_thread());
            }
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(dc);
                    return Err(error);
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }
    pub fn dc(&self) -> HDC {
        self.dc
    }
    pub fn width(&self) -> i32 {
        self.width
    }
    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn pixels(&self) -> Vec<u8> {
        let length = usize::try_from(self.width).unwrap_or_default()
            * usize::try_from(self.height).unwrap_or_default()
            * 4;
        // SAFETY: the owned 32-bit DIB is top-down and contains width times height contiguous four-byte pixels.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, length).to_vec()
        }
    }

    pub fn clear(&self, color: COLORREF) {
        let rectangle = RECT {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        // SAFETY: the brush is owned for this call and the rectangle and DC belong to this live surface.
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.dc, &rectangle, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: restoring the previous selection makes the owned bitmap deletable before its DC is released.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub fn bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: 40,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}
