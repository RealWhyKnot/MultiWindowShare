use multiwindowshare_core::{
    grid_layout::{SourceSize, Tile, compute, fit},
    mixer::mix_into,
    process_tree::{CreationTime, ProcessEntry, ProcessId, ProcessTree},
    ring_buffer::RingBuffer,
    updates::{assets::parse_integrity, releases::GithubRelease, version::ReleaseVersion},
};
use proptest::prelude::*;
use std::collections::VecDeque;

fn in_bounds(tile: Tile, width: i32, height: i32) -> bool {
    tile.width >= 0
        && tile.height >= 0
        && tile.left >= 0
        && tile.top >= 0
        && i64::from(tile.left) + i64::from(tile.width) <= i64::from(width)
        && i64::from(tile.top) + i64::from(tile.height) <= i64::from(height)
}

fn separate(first: Tile, second: Tile) -> bool {
    first.left >= second.left + second.width
        || second.left >= first.left + first.width
        || first.top >= second.top + second.height
        || second.top >= first.top + first.height
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x4d57_5302),
        ..ProptestConfig::default()
    })]

    #[test]
    fn ring_matches_a_bounded_queue(
        capacity in 1_usize..65,
        actions in prop::collection::vec((0_u8..3, prop::collection::vec(-100_i16..100, 0..40), 0_usize..80), 0..100)
    ) {
        let mut ring = RingBuffer::new(capacity).unwrap();
        let mut expected = VecDeque::new();
        for (operation, input, count) in actions {
            match operation {
                0 => {
                    let input: Vec<_> = input.iter().map(|&value| f32::from(value)).collect();
                    ring.write(&input);
                    for value in input {
                        if expected.len() == capacity { expected.pop_front(); }
                        expected.push_back(value);
                    }
                }
                1 => {
                    let mut destination = vec![999.0; count];
                    let read_count = count.min(expected.len());
                    prop_assert_eq!(ring.read(&mut destination), read_count);
                    for actual in &destination[..read_count] {
                        prop_assert_eq!(Some(*actual), expected.pop_front());
                    }
                    prop_assert!(
                        destination[read_count..]
                            .iter()
                            .all(|&value| value.to_bits() == 999.0_f32.to_bits())
                    );
                }
                _ => {
                    ring.discard(count);
                    expected.drain(..count.min(expected.len()));
                }
            }
            prop_assert_eq!(ring.len(), expected.len());
            prop_assert_eq!(ring.is_empty(), expected.is_empty());
        }
    }

    #[test]
    fn layouts_preserve_bounds_and_pixel_aspects(
        dimensions in prop::collection::vec((320_i32..3841, 320_i32..2161), 1..25),
        width in 320_i32..3841, height in 240_i32..2161
    ) {
        let sources: Vec<_> = dimensions.iter().map(|&(width, height)| SourceSize::new(width, height)).collect();
        let tiles = compute(&sources, width, height);
        prop_assert_eq!(tiles.len(), sources.len());
        prop_assert_eq!(&tiles, &compute(&sources, width, height));
        for (index, (tile, source)) in tiles.iter().zip(&sources).enumerate() {
            prop_assert!(in_bounds(*tile, width, height));
            let aspect = f64::from(source.width) / f64::from(source.height);
            prop_assert!((f64::from(tile.width) - f64::from(tile.height) * aspect).abs() <= 1.0 + aspect);
            for other in &tiles[index + 1..] { prop_assert!(separate(*tile, *other)); }
        }
    }

    #[test]
    fn fitted_layouts_stay_inside_even_canvases(
        dimensions in prop::collection::vec((640_i32..3841, 480_i32..2161), 1..17),
        half_width in 320_i32..1921, half_height in 240_i32..1081
    ) {
        let sources: Vec<_> = dimensions.iter().map(|&(width, height)| SourceSize::new(width, height)).collect();
        let fitted = fit(&sources, half_width * 2, half_height * 2);
        prop_assert_eq!(fitted.tiles.len(), sources.len());
        prop_assert_eq!(fitted.width % 2, 0);
        prop_assert_eq!(fitted.height % 2, 0);
        prop_assert!((2..=half_width * 2).contains(&fitted.width));
        prop_assert!((2..=half_height * 2).contains(&fitted.height));
        for (index, tile) in fitted.tiles.iter().enumerate() {
            prop_assert!(in_bounds(*tile, fitted.width, fitted.height));
            for other in &fitted.tiles[index + 1..] { prop_assert!(separate(*tile, *other)); }
        }
    }

    #[test]
    fn versions_round_trip_and_compare_numeric_components(
        left in prop::array::uniform4(0_i32..=i32::MAX),
        right in prop::array::uniform4(0_i32..=i32::MAX), beta in any::<bool>()
    ) {
        let suffix = if beta { "-beta" } else { "" };
        let text = format!("v{}.{}.{}.{}{suffix}+metadata", left[0], left[1], left[2], left[3]);
        let version = ReleaseVersion::parse(Some(&text)).unwrap();
        prop_assert_eq!(version.numbers(), left);
        prop_assert_eq!(ReleaseVersion::parse(Some(&version.to_string())), Some(version));
        let other = ReleaseVersion::parse(Some(&format!("{}.{}.{}.{}{suffix}", right[0], right[1], right[2], right[3]))).unwrap();
        prop_assert_eq!(version.cmp(&other), left.cmp(&right));
    }

    #[test]
    fn checksum_rows_round_trip(hash in "[0-9A-Fa-f]{64}", bytes in 1_i64..=i64::MAX) {
        let tsv = format!("name\tsha256\tbytes\r\na.exe\t{hash}\t{bytes}\r\n");
        let integrity = parse_integrity(&tsv, "a.exe").unwrap();
        prop_assert_eq!(integrity.sha256(), hash.to_ascii_lowercase());
        prop_assert_eq!(integrity.bytes(), u64::try_from(bytes).unwrap());
    }

    #[test]
    fn arbitrary_text_never_panics_in_update_parsers(text in "(?s).{0,300}") {
        let _ = ReleaseVersion::parse(Some(&text));
        let _ = parse_integrity(&text, "a.exe");
        let _ = serde_json::from_str::<GithubRelease>(&text);
    }

    #[test]
    fn mixer_matches_an_independent_scalar_sum(
        samples in prop::collection::vec((-1000_i16..1001, -1000_i16..1001), 0..200),
        gains in (-4_i16..5, -4_i16..5)
    ) {
        let left: Vec<_> = samples.iter().map(|&(value, _)| f32::from(value) / 1000.0).collect();
        let right: Vec<_> = samples.iter().map(|&(_, value)| f32::from(value) / 1000.0).collect();
        let gains = [f32::from(gains.0), f32::from(gains.1)];
        let mut output = vec![0.0; samples.len()];
        mix_into(&mut output, &[&left, &right], &gains).unwrap();
        for ((actual, left), right) in output.iter().zip(&left).zip(&right) {
            let sum = left * gains[0] + right * gains[1];
            let expected = sum.clamp(-1.0, 1.0);
            prop_assert!((actual - expected).abs() <= 1e-6);
        }
    }

    #[test]
    fn process_plans_remove_nested_and_duplicate_captures(
        count in 1_u32..80, choices in prop::collection::vec(1_u32..80, 0..100)
    ) {
        let entries: Vec<_> = (1..=count).map(|id| ProcessEntry {
            id: ProcessId(id), parent_id: ProcessId(id - 1), created_at: CreationTime(u64::from(id)),
        }).collect();
        let sources: Vec<_> = choices.iter().filter(|&&id| id <= count).map(|&id| ProcessId(id)).collect();
        let plan = ProcessTree::new(&entries).plan(&sources, ProcessId(100));
        let expected: Vec<_> = sources.iter().min_by_key(|id| id.0).copied().into_iter().collect();
        prop_assert_eq!(plan.capture, expected);
        prop_assert_eq!(plan.contains_self.len(), 0);
    }
}
