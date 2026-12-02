use super::{Tile, count_as_float, rounded_edge};

pub(super) fn uniform_grid(aspects: &[f64], columns: usize, width: i32, height: i32) -> Vec<Tile> {
    let rows = aspects.len().div_ceil(columns);
    let cell_width = f64::from(width) / count_as_float(columns);
    let cell_height = f64::from(height) / count_as_float(rows);
    aspects
        .iter()
        .enumerate()
        .map(|(index, aspect)| {
            let column = index % columns;
            let row = index / columns;
            let in_row = columns.min(aspects.len() - row * columns);
            let row_left = (f64::from(width) - count_as_float(in_row) * cell_width) / 2.0;
            let tile_width = cell_width.min(cell_height * aspect);
            let tile_height = tile_width / aspect;
            let left_pos =
                row_left + count_as_float(column) * cell_width + (cell_width - tile_width) / 2.0;
            let top_pos = count_as_float(row) * cell_height + (cell_height - tile_height) / 2.0;
            let left = rounded_edge(left_pos);
            let top = rounded_edge(top_pos);
            Tile::new(
                left,
                top,
                rounded_edge(left_pos + tile_width) - left,
                rounded_edge(top_pos + tile_height) - top,
            )
        })
        .collect()
}
