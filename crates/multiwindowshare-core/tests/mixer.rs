use multiwindowshare_core::mixer::{MixError, mix_into};

#[test]
fn sums_two_sources() {
    let mut destination = [0.0; 3];
    mix_into(
        &mut destination,
        &[&[0.1, 0.2, -0.3], &[0.2, -0.1, 0.1]],
        &[1.0, 1.0],
    )
    .unwrap();
    for (actual, expected) in destination.iter().zip([0.3, 0.1, -0.2]) {
        assert!((actual - expected).abs() <= 1e-6);
    }
}

#[test]
fn applies_per_source_gain() {
    let mut destination = [0.0; 2];
    mix_into(&mut destination, &[&[0.4, 0.4]], &[0.5]).unwrap();
    for actual in destination {
        assert!((actual - 0.2).abs() <= 1e-6);
    }
}

#[test]
fn clamps_an_overloaded_sum() {
    let mut destination = [0.0; 2];
    mix_into(&mut destination, &[&[0.9, -0.9], &[0.9, -0.9]], &[1.0, 1.0]).unwrap();
    assert!((destination[0] - 1.0).abs() <= 1e-6);
    assert!((destination[1] - -1.0).abs() <= 1e-6);
}

#[test]
fn rejects_a_gain_count_mismatch() {
    assert_eq!(
        mix_into(&mut [0.0], &[&[0.0]], &[1.0, 1.0]),
        Err(MixError::GainCountMismatch)
    );
}
