//! Exact line of sight over a `NavGrid`: integer arithmetic only, no sampling.

use crate::navgrid::{CELL_RAW, Cell, NavGrid};
use crate::vec2::Vec2;

impl NavGrid {
    /// True if the segment `a`-`b` (both clamped into the grid) only touches walkable
    /// cells. A move through a shared corner also needs both side cells walkable.
    /// At most `|dcol| + |drow|` moves, so the cost follows the segment length.
    pub fn line_of_sight(&self, a: Vec2, b: Vec2) -> bool {
        let size = self.size();
        let clamp = |v: Vec2| {
            (
                v.x.raw().clamp(0, size.x.raw()),
                v.y.raw().clamp(0, size.y.raw()),
            )
        };
        let ((ax, ay), (bx, by)) = (clamp(a), clamp(b));
        let (start, end) = (self.cell_of(a), self.cell_of(b));
        if !self.is_walkable(start) {
            return false;
        }
        let (dx, dy) = (
            (bx - ax).unsigned_abs() as i128,
            (by - ay).unsigned_abs() as i128,
        );
        // Next grid line ahead on one axis, and the next cell index.
        let ahead = |cur: u32, to: u32| {
            if to > cur {
                cur + 1
            } else {
                cur.wrapping_sub(1)
            }
        };
        let line = |cur: u32, to: u32| (if to > cur { cur + 1 } else { cur }) as i64 * CELL_RAW;

        let mut at = start;
        while at != end {
            let (go_x, go_y) = match (at.col != end.col, at.row != end.row) {
                (true, true) => {
                    // Compare crossing times |lx-ax|/dx and |ly-ay|/dy by cross-multiplying.
                    let tx = ((line(at.col, end.col) - ax).unsigned_abs() as i128) * dy;
                    let ty = ((line(at.row, end.row) - ay).unsigned_abs() as i128) * dx;
                    (tx <= ty, ty <= tx)
                }
                (x, _) => (x, !x),
            };
            let next = Cell::new(
                if go_x { ahead(at.col, end.col) } else { at.col },
                if go_y { ahead(at.row, end.row) } else { at.row },
            );
            if go_x
                && go_y
                && !(self.is_walkable(Cell::new(next.col, at.row))
                    && self.is_walkable(Cell::new(at.col, next.row)))
            {
                return false;
            }
            if !self.is_walkable(next) {
                return false;
            }
            at = next;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::fixed::Fixed;
    use crate::navgrid::NavGrid;
    use crate::navgrid::test_support::{XorShift, grid, random_grid};
    use crate::vec2::Vec2;
    use crate::world::test_support::v;

    #[test]
    fn open_grid_sees_everywhere() {
        let g = NavGrid::open(16, 16);
        assert!(g.line_of_sight(v(0, 0), v(1024, 1024)));
        assert!(g.line_of_sight(v(1024, 0), v(0, 1024)));
        assert!(g.line_of_sight(v(500, 500), v(500, 500)));
    }

    #[test]
    fn a_wall_blocks_the_view() {
        let g = grid(&["..#..", "..#..", "..#.."]);
        assert!(g.line_of_sight(v(32, 32), v(100, 32)));
        assert!(!g.line_of_sight(v(32, 32), v(200, 32)));
    }

    #[test]
    fn a_diagonal_through_a_corner_needs_both_side_cells() {
        assert!(!grid(&[".#", "#."]).line_of_sight(v(32, 32), v(96, 96)));
        assert!(!grid(&[".#", ".."]).line_of_sight(v(32, 32), v(96, 96)));
        assert!(!grid(&["..", "#."]).line_of_sight(v(32, 32), v(96, 96)));
        assert!(grid(&["..", ".."]).line_of_sight(v(32, 32), v(96, 96)));
        // mixed directions (+x, -y): the corner point itself sits in one side cell
        assert!(!grid(&["#.", ".."]).line_of_sight(v(32, 96), v(96, 32)));
        assert!(!grid(&["..", ".#"]).line_of_sight(v(32, 96), v(96, 32)));
        assert!(grid(&["..", ".."]).line_of_sight(v(32, 96), v(96, 32)));
    }

    #[test]
    fn a_slanted_segment_checks_only_the_cells_it_crosses() {
        assert!(grid(&["..", "#."]).line_of_sight(v(32, 10), v(96, 100)));
        assert!(!grid(&["..", "#."]).line_of_sight(v(10, 32), v(100, 96)));
        // shallow: crosses x = 64 first
        assert!(grid(&["...", "#.."]).line_of_sight(v(54, 44), v(154, 74)));
    }

    #[test]
    fn running_along_a_cell_border_belongs_to_the_positive_side_cell() {
        let g = grid(&["#.", "#."]);
        assert!(g.line_of_sight(v(64, 10), v(64, 100)));
    }

    #[test]
    fn an_endpoint_on_a_corner_belongs_to_the_positive_side_cell() {
        // (64,64) is in cell (1,1): reached from (0,1) by an orthogonal move, no corner rule
        assert!(grid(&["#.", ".."]).line_of_sight(v(32, 96), v(64, 64)));
        assert!(!grid(&["..", ".#"]).line_of_sight(v(32, 96), v(64, 64)));
    }

    #[test]
    fn blocked_start_or_end_cell_is_not_visible() {
        let g = grid(&["#.."]);
        assert!(!g.line_of_sight(v(32, 32), v(96, 32)));
        assert!(!g.line_of_sight(v(96, 32), v(32, 32)));
        assert!(!g.line_of_sight(v(32, 32), v(32, 32)));
    }

    #[test]
    fn points_outside_the_grid_are_clamped_not_fatal() {
        let g = NavGrid::open(4, 4);
        assert!(g.line_of_sight(v(-100, -100), v(100_000, 100_000)));
        let (lo, hi) = (Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
        assert!(g.line_of_sight(Vec2::new(lo, hi), Vec2::new(hi, lo)));
    }

    #[test]
    fn line_of_sight_is_symmetric() {
        let g = random_grid(7, 16, 16, 25);
        let mut rng = XorShift(0x5eed);
        let mut coord = || ((rng.next_u64() % 65) * 16) as i32;
        for _ in 0..2000 {
            let (a, b) = (v(coord(), coord()), v(coord(), coord()));
            assert_eq!(g.line_of_sight(a, b), g.line_of_sight(b, a), "{a:?} {b:?}");
        }
    }
}
