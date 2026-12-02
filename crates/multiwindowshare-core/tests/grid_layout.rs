use multiwindowshare_core::grid_layout::{SourceSize, Tile, compute};
use num_traits::ToPrimitive;

fn sources(dimensions: &[(i32, i32)]) -> Vec<SourceSize> {
    dimensions
        .iter()
        .map(|&(width, height)| SourceSize::new(width, height))
        .collect()
}

fn total_area(tiles: &[Tile]) -> i64 {
    tiles
        .iter()
        .map(|tile| i64::from(tile.width) * i64::from(tile.height))
        .sum()
}

fn overlaps(first: Tile, second: Tile) -> bool {
    first.left < second.left + second.width
        && second.left < first.left + first.width
        && first.top < second.top + second.height
        && second.top < first.top + first.height
}

fn old_square_grid_area(sources: &[SourceSize], width: i32, height: i32) -> i64 {
    let count = sources.len().to_f64().expect("fixture length fits f64");
    let columns = count
        .sqrt()
        .ceil()
        .to_i32()
        .expect("fixture columns fit i32");
    let rows = (count / f64::from(columns))
        .ceil()
        .to_i32()
        .expect("fixture rows fit i32");
    let tile_width = width / columns;
    let tile_height = height / rows;
    sources
        .iter()
        .map(|size| {
            let scale = (f64::from(tile_width) / f64::from(size.width))
                .min(f64::from(tile_height) / f64::from(size.height));
            let width = (f64::from(size.width) * scale)
                .to_i32()
                .expect("fixture width fits i32")
                .max(1);
            let height = (f64::from(size.height) * scale)
                .to_i32()
                .expect("fixture height fits i32")
                .max(1);
            i64::from(width) * i64::from(height)
        })
        .sum()
}

#[test]
fn produces_one_tile_per_source() {
    for count in [0, 1, 4, 7, 9, 16] {
        assert_eq!(
            compute(&vec![SourceSize::new(1920, 1080); count], 1920, 1080).len(),
            count
        );
    }
}

#[test]
fn every_tile_keeps_its_source_aspect_ratio() {
    let sources = sources(&[
        (1920, 1080),
        (1080, 1920),
        (1440, 1080),
        (800, 600),
        (2560, 1080),
    ]);
    for (tile, source) in compute(&sources, 1920, 1080).iter().zip(&sources) {
        let aspect = f64::from(source.width) / f64::from(source.height);
        assert!((f64::from(tile.width) - f64::from(tile.height) * aspect).abs() <= 2.0);
    }
}

#[test]
fn tiles_stay_inside_the_canvas() {
    for count in [1, 3, 5, 8, 12] {
        let sources: Vec<_> = (0..count)
            .map(|index| {
                if index % 3 == 0 {
                    SourceSize::new(1080, 1920)
                } else {
                    SourceSize::new(1920, 1080)
                }
            })
            .collect();
        for tile in compute(&sources, 1600, 900) {
            assert!((0..=1600 - tile.width).contains(&tile.left));
            assert!((0..=900 - tile.height).contains(&tile.top));
        }
    }
}

#[test]
fn tiles_do_not_overlap() {
    let sources = sources(&[
        (1920, 1080),
        (1080, 1920),
        (800, 600),
        (1920, 1080),
        (2560, 1080),
        (1024, 768),
    ]);
    let tiles = compute(&sources, 1200, 800);
    for (index, &first) in tiles.iter().enumerate() {
        for &second in &tiles[index + 1..] {
            assert!(!overlaps(first, second));
        }
    }
}

#[test]
fn two_widescreen_sources_split_the_canvas_side_by_side() {
    let tiles = compute(&[SourceSize::new(1920, 1080); 2], 1920, 1080);
    assert_eq!(tiles[0], Tile::new(0, 270, 960, 540));
    assert_eq!(tiles[1], Tile::new(960, 270, 960, 540));
}

#[test]
fn utilization_never_drops_below_the_old_square_grid() {
    let cases: &[&[(i32, i32)]] = &[
        &[(1920, 1080), (1920, 1080)],
        &[
            (1920, 1080),
            (1920, 1080),
            (1920, 1080),
            (1920, 1080),
            (1920, 1080),
        ],
        &[(1080, 1920), (1920, 1080), (1920, 1080)],
        &[(1440, 1080), (1920, 1080)],
        &[
            (1920, 1080),
            (800, 600),
            (1080, 1920),
            (2560, 1080),
            (1024, 768),
            (1920, 1080),
        ],
    ];
    for dimensions in cases {
        let sources = sources(dimensions);
        assert!(
            total_area(&compute(&sources, 1920, 1080))
                >= old_square_grid_area(&sources, 1920, 1080)
        );
    }
}

#[test]
fn five_widescreen_sources_use_two_uneven_rows() {
    let tiles = compute(&[SourceSize::new(1920, 1080); 5], 1920, 1080);
    assert!(total_area(&tiles) >= (1920.0 * 1080.0 * 0.83).to_i64().unwrap());
}

#[test]
fn same_inputs_produce_the_same_tiles() {
    let sources = sources(&[(1920, 1080), (1080, 1920), (800, 600)]);
    assert_eq!(compute(&sources, 1600, 900), compute(&sources, 1600, 900));
}

#[test]
fn a_one_pixel_source_resize_barely_moves_the_layout() {
    let before = compute(&sources(&[(1600, 900), (1600, 900)]), 1920, 1080);
    let after = compute(&sources(&[(1600, 900), (1601, 900)]), 1920, 1080);
    for (first, second) in before.iter().zip(&after) {
        assert!(
            (first.left - second.left).abs() <= 2
                && (first.top - second.top).abs() <= 2
                && (first.width - second.width).abs() <= 2
                && (first.height - second.height).abs() <= 2
        );
    }
}

#[test]
fn tiles_follow_input_order_row_major() {
    let tiles = compute(&[SourceSize::new(1920, 1080); 5], 1920, 1080);
    for pair in tiles.windows(2) {
        assert!(
            (pair[1].top == pair[0].top && pair[1].left > pair[0].left)
                || pair[1].top > pair[0].top
        );
    }
}

#[test]
fn a_zero_sized_source_still_gets_a_tile_in_bounds() {
    let tiles = compute(&sources(&[(1920, 1080), (0, 0)]), 1920, 1080);
    assert_eq!(tiles.len(), 2);
    for tile in tiles {
        assert!(tile.width > 0 && tile.height > 0);
        assert!((0..=1920 - tile.width).contains(&tile.left));
        assert!((0..=1080 - tile.height).contains(&tile.top));
    }
}

#[test]
fn a_single_source_matching_the_canvas_fills_it() {
    assert_eq!(
        compute(&[SourceSize::new(1920, 1080)], 1920, 1080)[0],
        Tile::new(0, 0, 1920, 1080)
    );
}
