use super::{Tile, count_as_float, rounded_edge};

pub(super) fn justified_rows(
    aspects: &[f64],
    row_count: usize,
    width: i32,
    height: i32,
) -> Vec<Tile> {
    let counts = partition_by_aspect(aspects, row_count);
    let mut offset = 0;
    let mut row_aspects = Vec::with_capacity(row_count);
    for &count in &counts {
        row_aspects.push(aspects[offset..offset + count].iter().sum::<f64>());
        offset += count;
    }
    let caps: Vec<_> = row_aspects
        .iter()
        .map(|aspect| f64::from(width) / aspect)
        .collect();
    let mut heights: Vec<_> = caps
        .iter()
        .map(|cap| (f64::from(height) / count_as_float(row_count)).min(*cap))
        .collect();
    let mut used: f64 = heights.iter().sum();
    for _ in 0..row_count {
        let leftover = f64::from(height) - used;
        let uncapped = heights
            .iter()
            .zip(&caps)
            .filter(|(height, cap)| **height < **cap - 0.01)
            .count();
        if leftover < 0.01 || uncapped == 0 {
            break;
        }
        let add = leftover / count_as_float(uncapped);
        for (height, cap) in heights.iter_mut().zip(&caps) {
            if *height < cap - 0.01 {
                let grown = (*height + add).min(*cap);
                used += grown - *height;
                *height = grown;
            }
        }
    }
    let mut tiles = Vec::with_capacity(aspects.len());
    let mut top_pos = (f64::from(height) - used) / 2.0;
    offset = 0;
    for ((count, row_aspect), row_height) in counts.iter().zip(&row_aspects).zip(&heights) {
        let top = rounded_edge(top_pos);
        let tile_height = rounded_edge(top_pos + row_height) - top;
        let mut left_pos = (f64::from(width) - row_aspect * row_height) / 2.0;
        for aspect in &aspects[offset..offset + count] {
            let left = rounded_edge(left_pos);
            left_pos += aspect * row_height;
            tiles.push(Tile::new(
                left,
                top,
                rounded_edge(left_pos) - left,
                tile_height,
            ));
        }
        offset += count;
        top_pos += row_height;
    }
    tiles
}

fn partition_by_aspect(aspects: &[f64], row_count: usize) -> Vec<usize> {
    let target = aspects.iter().sum::<f64>() / count_as_float(row_count);
    let mut counts = vec![0; row_count];
    let mut row = 0;
    let mut sum = 0.0;
    for (index, aspect) in aspects.iter().enumerate() {
        counts[row] += 1;
        sum += aspect;
        let sources_left = aspects.len() - index - 1;
        let rows_left = row_count - row - 1;
        if rows_left > 0
            && sources_left >= rows_left
            && (sum >= target || sources_left == rows_left)
        {
            row += 1;
            sum = 0.0;
        }
    }
    counts
}
