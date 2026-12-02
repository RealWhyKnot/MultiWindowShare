use multiwindowshare_core::{
    audio_mix::{AudioMix, AudioMixError},
    grid_layout::{SourceSize, compute, fit},
    mixer::{MixError, mix_into},
    process_tree::ProcessId,
    ring_buffer::{RingBuffer, RingBufferError},
    settled_size::SettledSize,
    updates::{
        assets::{IntegrityError, parse_integrity},
        releases::GithubRelease,
        version::ReleaseVersion,
    },
};
use std::time::Duration;

#[test]
fn zero_size_keeps_the_original_settling_sentinel_behavior() {
    let mut size = SettledSize::new(Duration::from_millis(300));
    assert!(size.offer(SourceSize::new(1920, 540), Duration::ZERO));
    assert!(size.offer(SourceSize::default(), Duration::from_millis(300)));
    assert_eq!(size.size(), SourceSize::default());
    assert!(size.offer(SourceSize::new(1920, 1080), Duration::from_millis(301)));
    assert_eq!(size.size(), SourceSize::new(1920, 1080));
}

#[test]
fn rejects_buffer_capacity_overflow_without_allocating() {
    assert!(matches!(
        RingBuffer::new(usize::MAX),
        Err(RingBufferError::CapacityOverflow)
    ));
    assert!(matches!(
        AudioMix::new(1, usize::MAX),
        Err(AudioMixError::InvalidLevels)
    ));
    assert!(matches!(
        AudioMix::new(0, 4),
        Err(AudioMixError::InvalidLevels)
    ));
}

#[test]
fn rejects_short_sources_before_changing_the_output() {
    let mut output = [0.7, 0.8];
    assert_eq!(
        mix_into(&mut output, &[&[0.1]], &[1.0]),
        Err(MixError::SourceTooShort)
    );
    assert_eq!(output, [0.7, 0.8]);
}

#[test]
fn mixes_duplicate_sources_once_and_clamps_the_combined_output() {
    let mut mix = AudioMix::new(1, 4).unwrap();
    mix.add(ProcessId(1));
    mix.add(ProcessId(1));
    mix.add(ProcessId(2));
    mix.write(ProcessId(1), &[0.9, -0.9]);
    mix.write(ProcessId(2), &[0.9, -0.9]);
    let mut output = [0.0; 2];
    mix.read(&mut output);
    assert_eq!(mix.len(), 2);
    assert_eq!(output, [1.0, -1.0]);
}

#[test]
fn version_components_keep_the_original_signed_32_bit_limits() {
    assert_eq!(
        ReleaseVersion::parse(Some("2147483647.2147483647.2147483647.2147483647"))
            .unwrap()
            .numbers(),
        [i32::MAX; 4]
    );
    for text in [
        "2147483648.1.1.0",
        "2026.1.1.2147483648",
        "2026. 1.1.0",
        "2026.１.1.0",
    ] {
        assert_eq!(ReleaseVersion::parse(Some(text)), None);
    }
    assert_eq!(
        ReleaseVersion::parse(Some(&format!("{}.1.1.0", "9".repeat(100_000)))),
        None
    );
}

#[test]
fn checksum_sizes_keep_the_original_signed_64_bit_limits() {
    let hash = "a".repeat(64);
    for size in ["9223372036854775808", "+1", " 1", "1 ", "-1"] {
        assert!(matches!(
            parse_integrity(&format!("a.exe\t{hash}\t{size}"), "a.exe"),
            Err(IntegrityError::InvalidSize { .. })
        ));
    }
    assert_eq!(
        parse_integrity(&format!("a.exe\t{hash}\t9223372036854775807"), "a.exe")
            .unwrap()
            .bytes(),
        9_223_372_036_854_775_807
    );
}

#[test]
fn a_malformed_first_checksum_row_is_not_replaced_by_a_later_row() {
    let tsv = format!("a.exe\tbroken\t10\na.exe\t{}\t10\n", "a".repeat(64));
    assert!(matches!(
        parse_integrity(&tsv, "a.exe"),
        Err(IntegrityError::InvalidHash { .. })
    ));
}

#[test]
fn github_json_keeps_wire_names_defaults_and_unknown_fields() {
    let release: GithubRelease = serde_json::from_str(r#"{
        "tag_name":"v2026.10.8.0", "future_field":true,
        "assets":[{"name":"MultiWindowShare.exe", "browser_download_url":"https://example.test/app.exe"}]
    }"#).unwrap();
    assert_eq!(release.tag_name, "v2026.10.8.0");
    assert_eq!(release.html_url, "");
    assert!(!release.is_draft);
    assert!(!release.is_prerelease);
    assert_eq!(release.assets[0].name, "MultiWindowShare.exe");
    assert_eq!(
        release.assets[0].browser_download_url,
        "https://example.test/app.exe"
    );
    let json = serde_json::to_string(&release).unwrap();
    assert_eq!(
        serde_json::from_str::<GithubRelease>(&json).unwrap(),
        release
    );
}

#[test]
fn many_windows_and_extreme_dimensions_stay_inside_the_canvas() {
    for sources in [
        vec![SourceSize::new(1920, 1080); 256],
        vec![
            SourceSize::new(i32::MAX, 1),
            SourceSize::new(1, i32::MAX),
            SourceSize::new(i32::MAX, i32::MAX),
        ],
    ] {
        for (width, height) in [(1920, 1080), (i32::MAX, i32::MAX)] {
            for tiles in [
                compute(&sources, width, height),
                fit(&sources, width, height).tiles,
            ] {
                assert_eq!(tiles.len(), sources.len());
                for tile in tiles {
                    assert!(tile.left >= 0 && tile.top >= 0 && tile.width >= 0 && tile.height >= 0);
                    assert!(i64::from(tile.left) + i64::from(tile.width) <= i64::from(width));
                    assert!(i64::from(tile.top) + i64::from(tile.height) <= i64::from(height));
                }
            }
        }
    }
}

#[test]
fn invalid_canvas_sizes_return_empty_layouts() {
    for (width, height) in [(0, 1080), (1920, 0), (-1, -1), (i32::MIN, i32::MIN)] {
        assert_eq!(
            compute(&[SourceSize::new(1920, 1080)], width, height).len(),
            0
        );
        let fitted = fit(&[SourceSize::new(1920, 1080)], width, height);
        assert_eq!((fitted.width, fitted.height), (width.max(2), height.max(2)));
        assert_eq!(fitted.tiles.len(), 0);
    }
}
