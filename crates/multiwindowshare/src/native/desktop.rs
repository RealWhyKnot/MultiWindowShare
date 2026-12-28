use super::wide;
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
    },
    core::{PCWSTR, Result},
};

const ACCESS: u32 = DESKTOP_CREATEWINDOW.0
    | DESKTOP_ENUMERATE.0
    | DESKTOP_READOBJECTS.0
    | DESKTOP_WRITEOBJECTS.0
    | DESKTOP_CREATEMENU.0;

pub struct Desktop {
    handle: HDESK,
    previous: Cell<Option<HDESK>>,
}

impl Desktop {
    pub fn create(name: &str) -> Result<Self> {
        let name = wide(name);
        // SAFETY: both name and default security parameters live for this call; the new handle is owned.
        unsafe {
            Ok(Self {
                handle: CreateDesktopW(
                    PCWSTR(name.as_ptr()),
                    PCWSTR::null(),
                    None,
                    DESKTOP_CONTROL_FLAGS(0),
                    ACCESS,
                    None,
                )?,
                previous: Cell::new(None),
            })
        }
    }

    pub fn open(name: &str) -> Result<Self> {
        let name = wide(name);
        // SAFETY: the terminated name is live and the returned desktop handle is owned by this value.
        unsafe {
            Ok(Self {
                handle: OpenDesktopW(
                    PCWSTR(name.as_ptr()),
                    DESKTOP_CONTROL_FLAGS(0),
                    false,
                    ACCESS,
                )?,
                previous: Cell::new(None),
            })
        }
    }

    pub fn attach_if_needed(name: &str) -> Result<Option<Self>> {
        if Self::current_name()?.eq_ignore_ascii_case(name) {
            return Ok(None);
        }
        let desktop = Self::open(name)?;
        desktop.attach()?;
        Ok(Some(desktop))
    }

    pub fn attach(&self) -> Result<()> {
        // SAFETY: the owned desktop handle remains live; Windows rejects threads that already own windows.
        unsafe {
            if self.previous.get().is_none() {
                let previous = GetThreadDesktop(GetCurrentThreadId())?;
                if previous != self.handle {
                    SetThreadDesktop(self.handle)?;
                    self.previous.set(Some(previous));
                }
            }
            Ok(())
        }
    }

    pub fn current_name() -> Result<String> {
        let mut text = [0_u16; 256];
        // SAFETY: the current thread handle is borrowed and text is a writable buffer of the supplied byte size.
        unsafe {
            let desktop = GetThreadDesktop(GetCurrentThreadId())?;
            GetUserObjectInformationW(
                HANDLE(desktop.0),
                UOI_NAME,
                Some(text.as_mut_ptr().cast()),
                512,
                None,
            )?;
        }
        let length = text
            .iter()
            .position(|&value| value == 0)
            .unwrap_or(text.len());
        Ok(String::from_utf16_lossy(&text[..length]))
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: the previous desktop is borrowed from this thread; restoring it releases our owned desktop association.
        unsafe {
            if let Some(previous) = self.previous.take()
                && let Err(error) = SetThreadDesktop(previous)
            {
                tracing::debug!(%error, "Could not restore desktop");
            }
            if let Err(error) = CloseDesktop(self.handle) {
                tracing::debug!(%error, "Could not close desktop");
            }
        }
    }
}
