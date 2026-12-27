use crate::grid_layout::SourceSize;
use std::time::Duration;

#[derive(Debug)]
pub struct SettledSize {
    settle_period: Duration,
    current: SourceSize,
    pending: SourceSize,
    pending_since: Duration,
}

impl SettledSize {
    #[must_use]
    pub fn new(settle_period: Duration) -> Self {
        Self {
            settle_period,
            current: SourceSize::default(),
            pending: SourceSize::default(),
            pending_since: Duration::ZERO,
        }
    }

    #[must_use]
    pub fn size(&self) -> SourceSize {
        self.current
    }

    pub fn offer(&mut self, size: SourceSize, now: Duration) -> bool {
        if size == self.current {
            self.pending = SourceSize::default();
            return false;
        }
        if self.current == SourceSize::default() {
            self.current = size;
            return true;
        }
        if size != self.pending {
            self.pending = size;
            self.pending_since = now;
            return false;
        }
        if now
            .checked_sub(self.pending_since)
            .is_some_and(|elapsed| elapsed >= self.settle_period)
        {
            self.current = size;
            self.pending = SourceSize::default();
            return true;
        }
        false
    }
}
