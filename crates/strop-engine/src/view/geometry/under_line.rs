use crate::view::{CellRect, ViewGeometry};

/// A5: place an overlay against its line, never on it. The caller supplies
/// the usable pane (without reserved rows or columns) in screen cells.
pub fn under_line(line_row: u16, column: u16, wanted: ViewGeometry, pane: CellRect) -> CellRect {
    let bottom = pane.y.saturating_add(pane.height);
    let right = pane.x.saturating_add(pane.width);
    let x = column.clamp(pane.x, right);
    let width = wanted.columns.min(right.saturating_sub(x));
    if !(pane.y..bottom).contains(&line_row) || width == 0 {
        return CellRect::new(x, pane.y, 0, 0);
    }
    let above = line_row.saturating_sub(pane.y);
    let below = bottom.saturating_sub(line_row.saturating_add(1));
    let rows = wanted.rows.min(pane.height.div_euclid(2));
    if below >= 4 || above == 0 {
        CellRect::new(x, line_row.saturating_add(1), width, rows.min(below))
    } else {
        let height = rows.min(above);
        CellRect::new(x, line_row.saturating_sub(height), width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_rows_below_is_the_threshold() {
        let pane = CellRect::new(5, 3, 70, 15);
        let wanted = ViewGeometry {
            columns: 64,
            rows: 9,
        };
        assert_eq!(
            under_line(13, 20, wanted, pane),
            CellRect::new(20, 14, 55, 4)
        );
        assert_eq!(under_line(14, 2, wanted, pane), CellRect::new(5, 7, 64, 7));
        assert_eq!(
            under_line(
                17,
                5,
                ViewGeometry {
                    columns: 10,
                    rows: 2
                },
                pane
            ),
            CellRect::new(5, 15, 10, 2)
        );
        let tiny = CellRect::new(5, 3, 20, 3);
        assert_eq!(under_line(3, 5, wanted, tiny), CellRect::new(5, 4, 20, 1));
    }

    #[test]
    fn contained_and_off_the_line() {
        for width in [0, 1, 32, 100, u16::MAX - 5] {
            for height in (0..=30).chain([u16::MAX - 3]) {
                let pane = CellRect::new(5, 3, width, height);
                let bottom = pane.y + height;
                for row in (0..=34).chain([bottom - 1, bottom]) {
                    for column in [0, 5, 6, 78, u16::MAX - 1, u16::MAX] {
                        for size in [0, 1, 6, u16::MAX] {
                            let wanted = ViewGeometry {
                                columns: size,
                                rows: size,
                            };
                            let rect = under_line(row, column, wanted, pane);
                            assert!(rect.x >= pane.x && rect.x + rect.width <= pane.x + width);
                            assert!(rect.y >= pane.y && rect.y + rect.height <= bottom);
                            assert!(rect.width <= size && rect.height <= size.min(height / 2));
                            assert!(!(rect.y..rect.y + rect.height).contains(&row));
                            if !(pane.y..bottom).contains(&row) || column >= pane.x + width {
                                assert_eq!(rect.height, 0);
                            }
                        }
                    }
                }
            }
        }
    }
}
