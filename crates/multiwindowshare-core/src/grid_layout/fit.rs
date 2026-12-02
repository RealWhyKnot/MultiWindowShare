use super::{FittedLayout, Scoring, SourceSize, Tile, best, bounds, rounded_edge};

#[must_use]
pub fn fit(sources: &[SourceSize], box_width: i32, box_height: i32) -> FittedLayout {
    if sources.is_empty() || box_width <= 0 || box_height <= 0 {
        return FittedLayout {
            width: box_width.max(2),
            height: box_height.max(2),
            tiles: Vec::new(),
        };
    }
    let candidate = best(sources, box_width, box_height, Scoring::Fitted);
    let mut scale = candidate.scale;
    let mut largest_source_ratio = 0.0_f64;
    for (source, tile) in sources.iter().zip(&candidate.tiles) {
        if source.width > 0 && source.height > 0 {
            largest_source_ratio =
                largest_source_ratio.max(f64::from(source.width) / (f64::from(tile.width) * scale));
        }
    }
    if largest_source_ratio > 0.0 {
        scale *= largest_source_ratio.min(1.0);
    }
    let bounds = bounds(&candidate.tiles);
    let tiles = candidate
        .tiles
        .iter()
        .map(|tile| {
            let left = rounded_edge(f64::from(tile.left - bounds.left) * scale);
            let top = rounded_edge(f64::from(tile.top - bounds.top) * scale);
            Tile::new(
                left,
                top,
                rounded_edge(f64::from(tile.left + tile.width - bounds.left) * scale) - left,
                rounded_edge(f64::from(tile.top + tile.height - bounds.top) * scale) - top,
            )
        })
        .collect();
    FittedLayout {
        width: even_within(rounded_edge(f64::from(bounds.width) * scale), box_width),
        height: even_within(rounded_edge(f64::from(bounds.height) * scale), box_height),
        tiles,
    }
}

fn even_within(size: i32, limit: i32) -> i32 {
    size.saturating_add(size & 1).min(limit.max(2)).max(2)
}
