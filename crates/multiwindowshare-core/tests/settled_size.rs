use multiwindowshare_core::{grid_layout::SourceSize, settled_size::SettledSize};
use std::time::Duration;

#[test]
fn the_first_size_applies_at_once() {
    let mut size = SettledSize::new(Duration::from_millis(300));
    assert!(size.offer(SourceSize::new(1920, 540), Duration::ZERO));
    assert_eq!(size.size(), SourceSize::new(1920, 540));
}

#[test]
fn a_new_size_waits_until_it_has_held_for_the_settle_period() {
    let mut size = SettledSize::new(Duration::from_millis(300));
    size.offer(SourceSize::new(1920, 540), Duration::ZERO);
    assert!(!size.offer(SourceSize::new(1920, 1080), Duration::from_millis(1000)));
    assert!(!size.offer(SourceSize::new(1920, 1080), Duration::from_millis(1299)));
    assert!(size.offer(SourceSize::new(1920, 1080), Duration::from_millis(1300)));
    assert_eq!(size.size(), SourceSize::new(1920, 1080));
}

#[test]
fn a_size_that_keeps_moving_never_applies() {
    let mut size = SettledSize::new(Duration::from_millis(300));
    size.offer(SourceSize::new(1920, 540), Duration::ZERO);
    for time in (0..2000).step_by(16) {
        assert!(!size.offer(
            SourceSize::new(1000 + time, 540),
            Duration::from_millis(u64::try_from(time).unwrap())
        ));
    }
    assert_eq!(size.size(), SourceSize::new(1920, 540));
}

#[test]
fn returning_to_the_current_size_cancels_the_pending_one() {
    let mut size = SettledSize::new(Duration::from_millis(300));
    size.offer(SourceSize::new(1920, 540), Duration::ZERO);
    size.offer(SourceSize::new(1920, 1080), Duration::from_millis(100));
    size.offer(SourceSize::new(1920, 540), Duration::from_millis(200));
    assert!(!size.offer(SourceSize::new(1920, 1080), Duration::from_millis(450)));
    assert_eq!(size.size(), SourceSize::new(1920, 540));
}
