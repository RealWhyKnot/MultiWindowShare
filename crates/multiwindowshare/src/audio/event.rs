use std::time::Duration;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED},
        System::Threading::{CreateEventW, WaitForSingleObject},
    },
    core::{Error, Result},
};

pub(super) struct Event(HANDLE);

impl Event {
    pub(super) fn new() -> Result<Self> {
        // SAFETY: default security and no name create a uniquely owned auto-reset event.
        unsafe { Ok(Self(CreateEventW(None, false, false, None)?)) }
    }
    pub(super) fn handle(&self) -> HANDLE {
        self.0
    }
    pub(super) fn wait(&self, duration: Duration) -> Result<()> {
        // SAFETY: this owner retains the handle for the entire bounded wait.
        unsafe {
            if WaitForSingleObject(
                self.0,
                u32::try_from(duration.as_millis()).unwrap_or(u32::MAX),
            ) == WAIT_FAILED
            {
                return Err(Error::from_thread());
            }
        }
        Ok(())
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: this handle is owned and all waits have returned before destruction.
        unsafe {
            if let Err(error) = CloseHandle(self.0) {
                tracing::debug!(%error, "Could not close audio event");
            }
        }
    }
}
