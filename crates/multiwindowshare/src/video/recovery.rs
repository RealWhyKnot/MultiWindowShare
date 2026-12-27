use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecoveryAction {
    Retry(Duration),
    Rebuild(Duration),
    Stop,
}

#[derive(Default)]
pub(super) struct Recovery {
    failures: u32,
    rebuilds: u32,
    clean_frames: u32,
}

impl Recovery {
    pub(super) fn frame_presented(&mut self) {
        self.failures = 0;
        self.clean_frames = self.clean_frames.saturating_add(1);
        if self.clean_frames >= 600 {
            self.rebuilds = 0;
        }
    }
    pub(super) fn render_failed(&mut self, is_device_lost: bool) -> RecoveryAction {
        self.clean_frames = 0;
        self.failures += 1;
        if !is_device_lost && self.failures < 50 {
            return RecoveryAction::Retry(Duration::from_millis(100));
        }
        self.failures = 0;
        self.request_rebuild()
    }
    pub(super) fn request_rebuild(&mut self) -> RecoveryAction {
        self.rebuilds += 1;
        if self.rebuilds > 5 {
            RecoveryAction::Stop
        } else {
            RecoveryAction::Rebuild(Duration::from_millis(u64::from(self.rebuilds) * 500))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_failures_retry_forty_nine_times_before_rebuilding() {
        let mut recovery = Recovery::default();
        for _ in 0..49 {
            assert_eq!(
                recovery.render_failed(false),
                RecoveryAction::Retry(Duration::from_millis(100))
            );
        }
        assert_eq!(
            recovery.render_failed(false),
            RecoveryAction::Rebuild(Duration::from_millis(500))
        );
        recovery.frame_presented();
        assert_eq!(
            recovery.render_failed(false),
            RecoveryAction::Retry(Duration::from_millis(100))
        );
    }
    #[test]
    fn device_loss_rebuilds_immediately_and_five_attempts_exhaust_the_budget() {
        let mut recovery = Recovery::default();
        for attempt in 1..=5 {
            assert_eq!(
                recovery.render_failed(true),
                RecoveryAction::Rebuild(Duration::from_millis(attempt * 500))
            );
        }
        assert_eq!(recovery.request_rebuild(), RecoveryAction::Stop);
    }
    #[test]
    fn six_hundred_clean_frames_restore_the_rebuild_budget() {
        let mut recovery = Recovery::default();
        for _ in 0..5 {
            recovery.request_rebuild();
        }
        for _ in 0..599 {
            recovery.frame_presented();
        }
        assert_eq!(recovery.request_rebuild(), RecoveryAction::Stop);
        recovery.frame_presented();
        assert_eq!(
            recovery.request_rebuild(),
            RecoveryAction::Rebuild(Duration::from_millis(500))
        );
    }
}
