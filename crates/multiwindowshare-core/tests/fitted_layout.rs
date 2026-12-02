use multiwindowshare_core::grid_layout::{SourceSize, Tile, compute, fit};

const MIXES: &[&[(i32, i32)]] = &[
    &[(1920, 1080)],
    &[(1920, 1080), (1920, 1080), (1920, 1080)],
    &[(1080, 1920), (1920, 1080)],
    &[(1080, 1920), (1080, 1920), (1080, 1920)],
    &[(2560, 1080), (1920, 1080), (1440, 1080)],
    &[
        (1920, 1080),
        (1801, 1013),
        (1080, 1920),
        (2560, 1080),
        (1024, 768),
        (1920, 1080),
        (1279, 719),
    ],
];

#[test]
fn two_widescreen_sources_crop_to_one_strip() {
    let fitted = fit(&[SourceSize::new(1920, 1080); 2], 1920, 1080);
    assert_eq!((fitted.width, fitted.height), (1920, 540));
    assert_eq!(fitted.tiles[0], Tile::new(0, 0, 960, 540));
    assert_eq!(fitted.tiles[1], Tile::new(960, 0, 960, 540));
}

#[test]
fn a_four_by_three_source_loses_its_pillarbox() {
    let fitted = fit(&[SourceSize::new(1600, 1200)], 1920, 1080);
    assert_eq!((fitted.width, fitted.height), (1440, 1080));
    assert_eq!(fitted.tiles[0], Tile::new(0, 0, 1440, 1080));
}

#[test]
fn a_small_source_keeps_its_own_resolution() {
    let fitted = fit(&[SourceSize::new(800, 600)], 1920, 1080);
    assert_eq!((fitted.width, fitted.height), (800, 600));
    assert_eq!(fitted.tiles[0], Tile::new(0, 0, 800, 600));
}

#[test]
fn one_large_source_keeps_the_canvas_at_the_box() {
    let fitted = fit(
        &[SourceSize::new(800, 600), SourceSize::new(2560, 1440)],
        1920,
        1080,
    );
    assert!(fitted.width == 1920 || fitted.height == 1080);
}

#[test]
fn a_source_with_no_frame_yet_fills_the_box_at_sixteen_by_nine() {
    let fitted = fit(&[SourceSize::new(0, 0)], 1920, 1080);
    assert_eq!((fitted.width, fitted.height), (1920, 1080));
    assert_eq!(fitted.tiles.len(), 1);
}

#[test]
fn no_sources_give_the_box_and_no_tiles() {
    let fitted = fit(&[], 1280, 720);
    assert_eq!((fitted.width, fitted.height), (1280, 720));
    assert_eq!(fitted.tiles.len(), 0);
}

#[test]
fn tiles_keep_aspect_stay_inside_and_never_overlap() {
    for dimensions in MIXES {
        let sources: Vec<_> = dimensions
            .iter()
            .map(|&(width, height)| SourceSize::new(width, height))
            .collect();
        let fitted = fit(&sources, 1920, 1080);
        assert!((2..=1920).contains(&fitted.width));
        assert!((2..=1080).contains(&fitted.height));
        assert_eq!(fitted.width % 2, 0);
        assert_eq!(fitted.height % 2, 0);
        for (index, (tile, source)) in fitted.tiles.iter().zip(&sources).enumerate() {
            assert!((0..=fitted.width - tile.width).contains(&tile.left));
            assert!((0..=fitted.height - tile.height).contains(&tile.top));
            let width_at_aspect =
                f64::from(tile.height) * f64::from(source.width) / f64::from(source.height);
            assert!((f64::from(tile.width) - width_at_aspect).abs() <= 2.0);
            for other in &fitted.tiles[index + 1..] {
                assert!(
                    !(tile.left < other.left + other.width
                        && other.left < tile.left + tile.width
                        && tile.top < other.top + other.height
                        && other.top < tile.top + tile.height)
                );
            }
        }
    }
}

#[test]
fn shown_in_the_box_the_tiles_are_never_smaller_than_the_letterboxed_layout() {
    for dimensions in MIXES {
        let sources: Vec<_> = dimensions
            .iter()
            .map(|&(width, height)| SourceSize::new(width, height))
            .collect();
        let fitted = fit(&sources, 1920, 1080);
        let shown = (1920.0 / f64::from(fitted.width)).min(1080.0 / f64::from(fitted.height));
        let fitted_area = fitted
            .tiles
            .iter()
            .map(|tile| f64::from(tile.width) * f64::from(tile.height))
            .sum::<f64>()
            * shown
            * shown;
        let letterboxed_area = compute(&sources, 1920, 1080)
            .iter()
            .map(|tile| f64::from(tile.width) * f64::from(tile.height))
            .sum::<f64>();
        assert!(fitted_area >= letterboxed_area * 0.99);
    }
}

#[test]
fn a_one_pixel_source_resize_keeps_the_canvas() {
    let before = fit(&[SourceSize::new(1600, 900); 2], 1920, 1080);
    let after = fit(
        &[SourceSize::new(1600, 900), SourceSize::new(1601, 900)],
        1920,
        1080,
    );
    assert!((before.width - after.width).abs() <= 2 && (before.height - after.height).abs() <= 2);
}
