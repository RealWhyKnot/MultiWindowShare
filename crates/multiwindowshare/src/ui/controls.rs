use crate::native::{WindowId, wide};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, LPARAM, WPARAM},
        Graphics::Gdi::HFONT,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, Result, w},
};

const SS_OWNERDRAW: u32 = 13;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlId {
    Layout,
    WindowLabel,
    Picker,
    SinkLabel,
    Sink,
    Buttons,
    Start,
    Resolution,
    ResolutionLabel,
    Status,
    Update,
}

impl ControlId {
    pub fn value(self) -> u16 {
        match self {
            Self::Layout => 100,
            Self::WindowLabel => 101,
            Self::Picker => 102,
            Self::SinkLabel => 103,
            Self::Sink => 104,
            Self::Buttons => 105,
            Self::Start => 106,
            Self::Resolution => 107,
            Self::ResolutionLabel => 108,
            Self::Status => 109,
            Self::Update => 110,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub is_virtual: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    windows: [WindowId; 11],
}

impl Controls {
    pub(super) fn new(parent: WindowId, font: HFONT, dpi: u32) -> Result<Self> {
        let mut windows = [WindowId::default(); 11];
        windows[0] = child(
            parent,
            ControlId::Layout,
            w!("MultiWindowSharePanel"),
            "",
            0,
        )?;
        let layout = windows[0];
        windows[1] = child(
            layout,
            ControlId::WindowLabel,
            w!("STATIC"),
            "Windows to share (toggle any time, even mid-share)",
            SS_OWNERDRAW,
        )?;
        windows[2] = child(
            layout,
            ControlId::Picker,
            WC_LISTVIEWW,
            "",
            LVS_REPORT
                | LVS_SINGLESEL
                | LVS_NOCOLUMNHEADER
                | LVS_OWNERDRAWFIXED
                | WS_BORDER.0
                | WS_TABSTOP.0,
        )?;
        windows[3] = child(
            layout,
            ControlId::SinkLabel,
            w!("STATIC"),
            "Audio sink (a virtual cable keeps the mix silent locally)",
            SS_OWNERDRAW,
        )?;
        windows[4] = child(
            layout,
            ControlId::Sink,
            w!("COMBOBOX"),
            "",
            CBS_DROPDOWNLIST.cast_unsigned() | WS_VSCROLL.0 | WS_TABSTOP.0,
        )?;
        windows[5] = child(
            layout,
            ControlId::Buttons,
            w!("MultiWindowSharePanel"),
            "",
            0,
        )?;
        windows[6] = child(
            windows[5],
            ControlId::Start,
            w!("BUTTON"),
            "Start",
            WS_TABSTOP.0,
        )?;
        windows[7] = child(
            windows[5],
            ControlId::Resolution,
            w!("COMBOBOX"),
            "",
            CBS_DROPDOWNLIST.cast_unsigned() | WS_TABSTOP.0,
        )?;
        windows[8] = child(
            windows[5],
            ControlId::ResolutionLabel,
            w!("STATIC"),
            "Stream resolution",
            SS_OWNERDRAW,
        )?;
        windows[9] = child(layout, ControlId::Status, w!("STATIC"), "", SS_OWNERDRAW)?;
        windows[10] = child(layout, ControlId::Update, WC_LINK, "", WS_TABSTOP.0)?;
        let controls = Self { windows };
        controls.set_font(font, dpi);
        super::painting::subclass_link(controls.get(ControlId::Update))?;
        super::combo::install(controls.get(ControlId::Sink))?;
        // SAFETY: the list view and initialized column are live for the synchronous insertion call.
        unsafe {
            let column = LVCOLUMNW {
                mask: LVCF_WIDTH,
                cx: 530,
                ..Default::default()
            };
            SendMessageW(
                controls.get(ControlId::Picker).handle(),
                LVM_INSERTCOLUMNW,
                Some(WPARAM(0)),
                Some(LPARAM(
                    std::ptr::from_ref(&column)
                        .expose_provenance()
                        .cast_signed(),
                )),
            );
            SendMessageW(
                controls.get(ControlId::Picker).handle(),
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                Some(WPARAM(0)),
                Some(LPARAM(
                    isize::try_from(LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER).unwrap_or_default(),
                )),
            );
        }
        Ok(controls)
    }

    pub(super) fn get(self, id: ControlId) -> WindowId {
        self.windows[usize::from(id.value() - 100)]
    }

    pub(super) fn set_font(self, font: HFONT, dpi: u32) {
        for window in self.windows {
            // SAFETY: each child borrows this live font; the owner replaces every selection before freeing it.
            unsafe {
                SendMessageW(
                    window.handle(),
                    WM_SETFONT,
                    Some(WPARAM(font.0.expose_provenance())),
                    Some(LPARAM(1)),
                );
            }
        }
        // SAFETY: CB_SETITEMHEIGHT receives only scalar heights for the live owner-drawn combo box.
        unsafe {
            SendMessageW(
                self.get(ControlId::Sink).handle(),
                CB_SETITEMHEIGHT,
                Some(WPARAM(usize::MAX)),
                Some(LPARAM(
                    isize::try_from(super::layout::pixels(17, dpi)).unwrap_or(17),
                )),
            );
        }
    }
}

fn child(
    parent: WindowId,
    id: ControlId,
    class: PCWSTR,
    text: &str,
    style: u32,
) -> Result<WindowId> {
    let text = wide(text);
    // SAFETY: class and text are terminated, the parent is live, and the numeric child ID is not a menu handle.
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        Ok(WindowId::from_handle(CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(text.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | style),
            0,
            0,
            1,
            1,
            Some(parent.handle()),
            Some(HMENU(std::ptr::with_exposed_provenance_mut(usize::from(
                id.value(),
            )))),
            Some(instance),
            None,
        )?))
    }
}

pub(super) fn replace_choices(window: WindowId, names: &[String], selected: Option<usize>) {
    // SAFETY: combo messages are synchronous, and each terminated string remains live through CB_ADDSTRING.
    unsafe {
        SendMessageW(window.handle(), CB_RESETCONTENT, None, None);
        for name in names {
            let text = wide(name);
            SendMessageW(
                window.handle(),
                CB_ADDSTRING,
                None,
                Some(LPARAM(text.as_ptr().expose_provenance().cast_signed())),
            );
        }
        SendMessageW(
            window.handle(),
            CB_SETCURSEL,
            Some(WPARAM(selected.unwrap_or(usize::MAX))),
            None,
        );
    }
}
