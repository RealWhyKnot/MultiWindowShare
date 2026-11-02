use multiwindowshare_core::audio_mix::{AudioMix, AudioMixError};
use multiwindowshare_core::process_tree::ProcessId;

#[test]
fn stays_silent_until_a_source_has_primed() {
    let mut mix = AudioMix::new(4, 16).unwrap();
    mix.add(ProcessId(1));
    mix.write(ProcessId(1), &[0.5, 0.5]);
    let mut destination = [0.0; 2];
    mix.read(&mut destination);
    assert_eq!(destination, [0.0, 0.0]);
}

#[test]
fn plays_a_primed_source_in_order() {
    let mut mix = AudioMix::new(4, 16).unwrap();
    mix.add(ProcessId(1));
    mix.write(ProcessId(1), &[0.1, 0.2, 0.3, 0.4]);
    let mut destination = [0.0; 4];
    mix.read(&mut destination);
    assert_eq!(destination, [0.1, 0.2, 0.3, 0.4]);
}

#[test]
fn sums_sources() {
    let mut mix = AudioMix::new(2, 16).unwrap();
    mix.add(ProcessId(1));
    mix.add(ProcessId(2));
    mix.write(ProcessId(1), &[0.1, 0.2]);
    mix.write(ProcessId(2), &[0.3, -0.4]);
    let mut destination = [0.0; 2];
    mix.read(&mut destination);
    assert!((destination[0] - 0.4).abs() <= 1e-6);
    assert!((destination[1] - -0.2).abs() <= 1e-6);
}

#[test]
fn pads_an_underrun_with_silence_and_primes_again() {
    let mut mix = AudioMix::new(2, 16).unwrap();
    mix.add(ProcessId(1));
    mix.write(ProcessId(1), &[0.5, 0.5]);
    let mut destination = [0.0; 4];
    mix.read(&mut destination);
    assert_eq!(destination, [0.5, 0.5, 0.0, 0.0]);
    mix.write(ProcessId(1), &[0.7]);
    let mut next = [0.0];
    mix.read(&mut next);
    assert_eq!(next, [0.0]);
}

#[test]
fn trims_a_source_that_runs_ahead_back_to_the_prime_level() {
    let mut mix = AudioMix::new(2, 4).unwrap();
    mix.add(ProcessId(1));
    mix.write(ProcessId(1), &[0.1, 0.2, 0.3, 0.4]);
    mix.write(ProcessId(1), &[0.5]);
    let mut destination = [0.0; 2];
    mix.read(&mut destination);
    assert_eq!(destination, [0.4, 0.5]);
    let mut rest = [0.0];
    mix.read(&mut rest);
    assert_eq!(rest, [0.0]);
}

#[test]
fn ignores_writes_for_unknown_or_removed_sources() {
    let mut mix = AudioMix::new(1, 4).unwrap();
    mix.write(ProcessId(9), &[0.5]);
    mix.add(ProcessId(1));
    mix.remove(ProcessId(1));
    mix.write(ProcessId(1), &[0.5]);
    let mut destination = [0.0];
    mix.read(&mut destination);
    assert_eq!(destination, [0.0]);
    assert_eq!(mix.len(), 0);
}

#[test]
fn rejects_a_prime_level_above_the_cap() {
    assert!(matches!(
        AudioMix::new(8, 4),
        Err(AudioMixError::InvalidLevels)
    ));
}
