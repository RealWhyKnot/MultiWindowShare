use super::UpdateError;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

#[derive(Clone, Default)]
pub struct DownloadProgress {
    is_cancelled: Arc<AtomicBool>,
    percent: Arc<AtomicU32>,
}

impl DownloadProgress {
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Acquire)
    }
    pub fn set_percent(&self, percent: u32) {
        self.percent.store(percent.min(100), Ordering::Release);
    }
    pub fn percent(&self) -> u32 {
        self.percent.load(Ordering::Acquire)
    }
    pub(super) fn check(&self) -> Result<(), UpdateError> {
        if self.is_cancelled() {
            Err(UpdateError::Cancelled)
        } else {
            Ok(())
        }
    }
}
