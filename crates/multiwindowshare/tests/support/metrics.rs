use super::{CheckResult, require_private_desktop};
use multiwindowshare::native::WindowId;
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::BOOL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Bounds {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Control {
    pub handle: usize,
    pub id: i32,
    pub role: String,
    pub class: String,
    pub text: String,
    pub client_rect: Bounds,
    pub parent_rect: Bounds,
    pub font_face: String,
    pub font_height: i32,
    pub font_points: f64,
    pub font_source: String,
    pub dpi: u32,
    pub is_visible: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub client: Bounds,
    pub dpi: u32,
    pub controls: Vec<Control>,
}

struct Enumeration {
    root: WindowId,
    controls: Vec<Control>,
    error: Option<Box<dyn std::error::Error>>,
}

pub(crate) fn rectangle(window: WindowId, relative_to: WindowId) -> CheckResult<Bounds> {
    let mut rectangle = RECT::default();
    // SAFETY: the borrowed HWNDs are queried into live RECT/POINT buffers; MapWindowPoints converts the two corners.
    unsafe {
        GetWindowRect(window.handle(), &mut rectangle)?;
        let mut points = [
            POINT {
                x: rectangle.left,
                y: rectangle.top,
            },
            POINT {
                x: rectangle.right,
                y: rectangle.bottom,
            },
        ];
        MapWindowPoints(None, Some(relative_to.handle()), &mut points);
        Ok(Bounds {
            left: points[0].x,
            top: points[0].y,
            width: points[1].x - points[0].x,
            height: points[1].y - points[0].y,
        })
    }
}

pub(crate) fn inspect(root: WindowId) -> CheckResult<Snapshot> {
    require_private_desktop()?;
    let mut enumeration = Enumeration {
        root,
        controls: Vec::new(),
        error: None,
    };
    // SAFETY: synchronous enumeration borrows the live Enumeration exclusively for callbacks.
    unsafe {
        let _ = EnumChildWindows(
            Some(root.handle()),
            Some(child),
            LPARAM(
                std::ptr::from_mut(&mut enumeration)
                    .expose_provenance()
                    .cast_signed(),
            ),
        );
    }
    if let Some(error) = enumeration.error {
        return Err(error);
    }
    let client = root.client_rect()?;
    // SAFETY: GetDpiForWindow only queries the borrowed window.
    let dpi = unsafe { GetDpiForWindow(root.handle()) };
    Ok(Snapshot {
        client: Bounds {
            left: 0,
            top: 0,
            width: client.right,
            height: client.bottom,
        },
        dpi,
        controls: enumeration.controls,
    })
}

unsafe extern "system" fn child(window: HWND, parameter: LPARAM) -> BOOL {
    // SAFETY: EnumChildWindows receives the live unique Enumeration pointer passed by inspect.
    let enumeration = unsafe {
        &mut *std::ptr::with_exposed_provenance_mut::<Enumeration>(parameter.0.cast_unsigned())
    };
    match control(WindowId::from_handle(window), enumeration.root) {
        Ok(control) => enumeration.controls.push(control),
        Err(error) => {
            enumeration.error = Some(error);
            return false.into();
        }
    }
    true.into()
}

fn control(window: WindowId, root: WindowId) -> CheckResult<Control> {
    let mut class = [0_u16; 256];
    let mut font = LOGFONTW::default();
    // SAFETY: class/font outputs have the specified sizes; WM_GETFONT returns a borrowed font inspected before returning.
    let (id, class_length, dpi, parent, is_visible) = unsafe {
        let font_handle = SendMessageW(window.handle(), WM_GETFONT, None, None);
        if font_handle.0 != 0 {
            GetObjectW(
                HGDIOBJ(std::ptr::with_exposed_provenance_mut(
                    font_handle.0.cast_unsigned(),
                )),
                i32::try_from(size_of::<LOGFONTW>())?,
                Some(std::ptr::from_mut(&mut font).cast()),
            );
        }
        (
            GetDlgCtrlID(window.handle()),
            GetClassNameW(window.handle(), &mut class),
            GetDpiForWindow(window.handle()),
            GetParent(window.handle())?,
            IsWindowVisible(window.handle()).as_bool(),
        )
    };
    let text = control_text(window);
    let class = String::from_utf16_lossy(&class[..usize::try_from(class_length)?]);
    let face_length = font
        .lfFaceName
        .iter()
        .position(|&character| character == 0)
        .unwrap_or(font.lfFaceName.len());
    let font_face = String::from_utf16_lossy(&font.lfFaceName[..face_length]);
    let role = role(id, &class, &text);
    Ok(Control {
        handle: window.value(),
        id,
        role,
        class,
        text,
        client_rect: rectangle(window, root)?,
        parent_rect: rectangle(window, WindowId::from_handle(parent))?,
        font_face,
        font_height: font.lfHeight,
        font_points: f64::from(font.lfHeight.abs()) * 72.0 / f64::from(dpi),
        font_source: "WM_GETFONT".to_owned(),
        dpi,
        is_visible,
    })
}

fn control_text(window: WindowId) -> String {
    let mut buffer = vec![0_u16; 65536];
    // SAFETY: WM_GETTEXT is a synchronous system message, marshalled across processes into this live UTF-16 buffer.
    unsafe {
        SendMessageW(
            window.handle(),
            WM_GETTEXT,
            Some(WPARAM(buffer.len())),
            Some(LPARAM(
                buffer.as_mut_ptr().expose_provenance().cast_signed(),
            )),
        );
    }
    let length = buffer
        .iter()
        .position(|&character| character == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

fn role(id: i32, class: &str, text: &str) -> String {
    let explicit = match id {
        100 => "Layout",
        101 => "WindowLabel",
        102 => "Picker",
        103 => "SinkLabel",
        104 => "Sink",
        105 => "Buttons",
        106 => "Start",
        107 => "Resolution",
        108 => "ResolutionLabel",
        109 => "Status",
        110 => "Update",
        _ => "",
    };
    if !explicit.is_empty() {
        return explicit.to_owned();
    }
    if class.contains("SysHeader") {
        return "PickerHeader".to_owned();
    }
    text.to_owned()
}
