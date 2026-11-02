use crate::{
    native::{
        WindowId,
        enumeration::{CaptureTarget, is_alive},
        wide,
    },
    preview::{Sweep, Thumbnail},
};
use std::collections::HashSet;
use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::{
            Controls::*,
            WindowsAndMessaging::{SendMessageW, WM_SETREDRAW},
        },
    },
    core::{PWSTR, Result},
};

#[derive(Clone)]
pub(super) struct Row {
    pub target: CaptureTarget,
    pub is_checked: bool,
    pub thumbnail: Option<Thumbnail>,
}

pub(super) struct Picker {
    pub rows: Vec<Row>,
    images: HIMAGELIST,
}

impl Picker {
    pub(super) fn new(window: WindowId, dpi: u32) -> Result<Self> {
        // SAFETY: the newly owned image list fixes row height; the list view only borrows it until destruction.
        unsafe {
            let images = ImageList_Create(1, super::layout::pixels(63, dpi), ILC_COLOR32, 0, 1);
            if images.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            SendMessageW(
                window.handle(),
                LVM_SETIMAGELIST,
                Some(WPARAM(usize::try_from(LVSIL_SMALL).unwrap_or_default())),
                Some(LPARAM(images.0)),
            );
            Ok(Self {
                rows: Vec::new(),
                images,
            })
        }
    }

    pub(super) fn resize(&self, window: WindowId, dpi: u32) {
        // SAFETY: the empty image list is owned; the live picker borrows it and recalculates row height on reassignment.
        unsafe {
            let _ = ImageList_SetIconSize(self.images, 1, super::layout::pixels(63, dpi));
            SendMessageW(
                window.handle(),
                LVM_SETIMAGELIST,
                Some(WPARAM(usize::try_from(LVSIL_SMALL).unwrap_or_default())),
                Some(LPARAM(self.images.0)),
            );
        }
    }

    pub(super) fn reconcile(&mut self, window: WindowId, mut sweep: Sweep) {
        let alive: HashSet<_> = sweep.windows.iter().map(|target| target.window).collect();
        // SAFETY: all list-view messages are synchronous and their item buffers remain live for each call.
        unsafe {
            SendMessageW(window.handle(), WM_SETREDRAW, Some(WPARAM(0)), None);
            for index in (0..self.rows.len()).rev() {
                let row = &self.rows[index];
                if !alive.contains(&row.target.window)
                    && !(row.is_checked && is_alive(row.target.window))
                {
                    self.rows.remove(index);
                    SendMessageW(window.handle(), LVM_DELETEITEM, Some(WPARAM(index)), None);
                }
            }
            for target in sweep.windows {
                let index = if let Some(index) = self
                    .rows
                    .iter()
                    .position(|row| row.target.window == target.window)
                {
                    if self.rows[index].target.title != target.title {
                        set_item(window, index, &target.title, LVM_SETITEMW);
                    }
                    index
                } else {
                    let index = self.rows.len();
                    set_item(window, index, &target.title, LVM_INSERTITEMW);
                    self.rows.push(Row {
                        target: target.clone(),
                        is_checked: false,
                        thumbnail: None,
                    });
                    index
                };
                let row = &mut self.rows[index];
                row.target = target;
                if let Some(thumbnail) = sweep.thumbnails.remove(&row.target.window) {
                    row.thumbnail = Some(thumbnail);
                }
            }
            SendMessageW(window.handle(), WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ =
                windows::Win32::Graphics::Gdi::InvalidateRect(Some(window.handle()), None, false);
        }
    }

    pub(super) fn checked(&self) -> Vec<CaptureTarget> {
        self.rows
            .iter()
            .filter(|row| row.is_checked)
            .map(|row| row.target.clone())
            .collect()
    }
}

fn set_item(window: WindowId, index: usize, text: &str, message: u32) {
    let mut text = wide(text);
    let item = LVITEMW {
        mask: LVIF_TEXT,
        iItem: i32::try_from(index).unwrap_or(i32::MAX),
        pszText: PWSTR(text.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: the item and terminated text are live until the synchronous list-view call returns.
    unsafe {
        SendMessageW(
            window.handle(),
            message,
            None,
            Some(LPARAM(
                std::ptr::from_ref(&item).expose_provenance().cast_signed(),
            )),
        );
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        // SAFETY: the containing window destroys its list view before dropping this owned image list.
        unsafe {
            let _ = ImageList_Destroy(Some(self.images));
        }
    }
}
