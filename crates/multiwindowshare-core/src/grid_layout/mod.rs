mod fit;
mod rows;
mod uniform;

pub use fit::fit;
use num_traits::ToPrimitive;

const FALLBACK_ASPECT: f64 = 16.0 / 9.0;
const FIT_SCORE_MARGIN: f64 = 1e-3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceSize {
    pub width: i32,
    pub height: i32,
}

impl SourceSize {
    #[must_use]
    pub const fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tile {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Tile {
    #[must_use]
    pub const fn new(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct FittedLayout {
    pub width: i32,
    pub height: i32,
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Copy)]
enum Scoring {
    Canvas,
    Fitted,
}

struct Candidate {
    tiles: Vec<Tile>,
    scale: f64,
    score: f64,
}

#[must_use]
pub fn compute(sources: &[SourceSize], canvas_width: i32, canvas_height: i32) -> Vec<Tile> {
    if sources.is_empty() || canvas_width <= 0 || canvas_height <= 0 {
        return Vec::new();
    }
    best(sources, canvas_width, canvas_height, Scoring::Canvas).tiles
}

fn best(sources: &[SourceSize], width: i32, height: i32, scoring: Scoring) -> Candidate {
    let aspects: Vec<_> = sources
        .iter()
        .map(|size| {
            if size.width > 0 && size.height > 0 {
                f64::from(size.width) / f64::from(size.height)
            } else {
                FALLBACK_ASPECT
            }
        })
        .collect();
    let mut best = Candidate {
        tiles: Vec::new(),
        scale: 1.0,
        score: -1.0,
    };
    for rows in 1..=aspects.len() {
        consider(
            &mut best,
            rows::justified_rows(&aspects, rows, width, height),
            width,
            height,
            scoring,
        );
    }
    for columns in (1..=aspects.len()).rev() {
        consider(
            &mut best,
            uniform::uniform_grid(&aspects, columns, width, height),
            width,
            height,
            scoring,
        );
    }
    best
}

fn consider(best: &mut Candidate, tiles: Vec<Tile>, width: i32, height: i32, scoring: Scoring) {
    let area: f64 = tiles
        .iter()
        .map(|tile| f64::from(tile.width) * f64::from(tile.height))
        .sum();
    let (scale, threshold) = match scoring {
        Scoring::Canvas => (1.0, best.score),
        Scoring::Fitted => {
            let bounds = bounds(&tiles);
            let scale = (f64::from(width) / f64::from(bounds.width.max(1)))
                .min(f64::from(height) / f64::from(bounds.height.max(1)));
            (scale, best.score * (1.0 + FIT_SCORE_MARGIN))
        }
    };
    let score = area * scale * scale;
    if score > threshold {
        *best = Candidate {
            tiles,
            scale,
            score,
        };
    }
}

fn bounds(tiles: &[Tile]) -> Tile {
    let Some(first) = tiles.first() else {
        return Tile::default();
    };
    let (mut left, mut top) = (first.left, first.top);
    let (mut right, mut bottom) = (first.left + first.width, first.top + first.height);
    for tile in tiles.iter().skip(1) {
        left = left.min(tile.left);
        top = top.min(tile.top);
        right = right.max(tile.left + tile.width);
        bottom = bottom.max(tile.top + tile.height);
    }
    Tile::new(left, top, right - left, bottom - top)
}

fn rounded_edge(value: f64) -> i32 {
    value
        .clamp(0.0, f64::from(i32::MAX))
        .round_ties_even()
        .to_i32()
        .expect("finite canvas coordinates are clamped to i32")
}

fn count_as_float(count: usize) -> f64 {
    count.to_f64().expect("a slice length fits a finite f64")
}
