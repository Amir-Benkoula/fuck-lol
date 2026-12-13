//! A* over the cells of a `NavGrid`: integer costs only, ties never depend on insertion order.

use crate::Fixed;
use crate::navgrid::{Cell, NavGrid};
use crate::vec2::Vec2;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Neighbour order: N, E, S, W, NE, SE, SW, NW as (dcol, drow).
const STEPS: [(i64, i64); 8] = [
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (1, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
];

impl NavGrid {
    /// The walkable cell closest to `cell` (squared distance between cell indices),
    /// `cell` itself if walkable. Ties: lowest row, then lowest column.
    pub(crate) fn nearest_walkable(&self, cell: Cell) -> Cell {
        let dist = |a: u32, b: u32| (a.abs_diff(b) as u128).pow(2);
        let mut best: Option<(u128, Cell)> = None;
        for row in 0..self.height() {
            for col in 0..self.width() {
                let c = Cell::new(col, row);
                if !self.is_walkable(c) {
                    continue;
                }
                let d = dist(col, cell.col) + dist(row, cell.row);
                // Strictly less keeps the first (lowest row, then column) on ties.
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, c));
                }
            }
        }
        best.expect("a NavGrid always has a walkable cell").1
    }

    /// Waypoints from `from` to `to` (clamped into the grid), each in line of sight of the
    /// previous one; never empty, the last is the destination. A blocked or unreachable
    /// target ends at a walkable cell center. Panics if `from` is on a blocked cell.
    pub fn find_path(&self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        let size = self.size();
        let to = Vec2::new(
            Fixed::from_raw(to.x.raw().clamp(0, size.x.raw())),
            Fixed::from_raw(to.y.raw().clamp(0, size.y.raw())),
        );
        let goal = self.cell_of(to);
        let cells = self.cell_path(self.cell_of(from), goal);
        let last = *cells.last().expect("a cell path is never empty");
        let destination = if last == goal && self.is_walkable(goal) {
            to
        } else {
            self.center_of(last)
        };

        let inner = cells.len().saturating_sub(1).max(1);
        let candidates = cells[1..inner]
            .iter()
            .map(|&c| self.center_of(c))
            .chain([destination]);
        let (mut anchor, mut pending, mut path) = (from, None, Vec::new());
        for candidate in candidates {
            if !self.line_of_sight(anchor, candidate) {
                // Consecutive cells are valid steps, so the new anchor sees `candidate`.
                anchor = pending.expect("the anchor always sees the next cell center");
                path.push(anchor);
            }
            pending = Some(candidate);
        }
        path.push(destination);
        path
    }

    /// Cells from `start` to the cell reached, both included. A blocked goal is replaced
    /// by its nearest walkable cell; an unreachable goal ends at the reachable cell
    /// closest to it. Panics with "start" if `start` is blocked.
    pub(crate) fn cell_path(&self, start: Cell, goal: Cell) -> Vec<Cell> {
        assert!(self.is_walkable(start), "start cell is blocked");
        let goal = if self.is_walkable(goal) {
            goal
        } else {
            self.nearest_walkable(goal)
        };
        let width = self.width();
        let index = |c: Cell| c.row * width + c.col;
        let cell_at = |i: u32| Cell::new(i % width, i / width);
        // Octile distance with costs 10 straight, 14 diagonal.
        let h_of = |c: Cell| {
            let (dx, dy) = (c.col.abs_diff(goal.col), c.row.abs_diff(goal.row));
            10 * (dx + dy) - 6 * dx.min(dy)
        };

        let cells = (width * self.height()) as usize;
        let mut g = vec![u32::MAX; cells];
        let mut parent = vec![u32::MAX; cells];
        let mut open = BinaryHeap::new();
        g[index(start) as usize] = 0;
        open.push(Reverse((h_of(start), h_of(start), index(start))));
        // Reached cell closest to the goal: lowest (h, g, index).
        let mut best = (u32::MAX, 0, 0);
        while let Some(Reverse((f, h, i))) = open.pop() {
            let cur_g = f - h;
            if cur_g > g[i as usize] {
                continue; // stale entry
            }
            best = best.min((h, cur_g, i));
            let at = cell_at(i);
            if at == goal {
                break;
            }
            for (dc, dr) in STEPS {
                let (nc, nr) = (at.col as i64 + dc, at.row as i64 + dr);
                if nc < 0 || nr < 0 || nc >= width as i64 || nr >= self.height() as i64 {
                    continue;
                }
                let next = Cell::new(nc as u32, nr as u32);
                if !self.is_walkable(next) {
                    continue;
                }
                let diagonal = dc != 0 && dr != 0;
                if diagonal
                    && !(self.is_walkable(Cell::new(next.col, at.row))
                        && self.is_walkable(Cell::new(at.col, next.row)))
                {
                    continue;
                }
                let new_g = cur_g + if diagonal { 14 } else { 10 };
                let n = index(next);
                if new_g < g[n as usize] {
                    g[n as usize] = new_g;
                    parent[n as usize] = i;
                    let nh = h_of(next);
                    open.push(Reverse((new_g + nh, nh, n)));
                }
            }
        }

        let mut path = vec![cell_at(best.2)];
        while parent[best.2 as usize] != u32::MAX {
            best.2 = parent[best.2 as usize];
            path.push(cell_at(best.2));
        }
        path.reverse();
        path
    }
}

#[cfg(test)]
mod tests {
    use crate::navgrid::test_support::{XorShift, grid, random_grid};
    use crate::navgrid::{Cell, NavGrid};
    use crate::world::test_support::v;
    use crate::{Fixed, Vec2};
    use std::collections::BTreeSet;

    fn c(col: u32, row: u32) -> Cell {
        Cell::new(col, row)
    }

    fn step_cost(a: Cell, b: Cell) -> u32 {
        if a.col != b.col && a.row != b.row {
            14
        } else {
            10
        }
    }

    #[test]
    fn equal_f_prefers_the_lower_h() {
        let path = NavGrid::open(3, 3).cell_path(c(0, 0), c(2, 1));
        assert_eq!(path, vec![c(0, 0), c(1, 1), c(2, 1)]);
    }

    #[test]
    fn closest_reachable_cell_ties_break_by_cost_then_index() {
        let g = grid(&[".....", ".###.", ".#.#.", ".###.", "....."]);
        assert_eq!(g.cell_path(c(0, 0), c(2, 2)).last(), Some(&c(2, 0)));
        assert_eq!(g.cell_path(c(0, 1), c(2, 2)).last(), Some(&c(0, 2)));
    }

    #[test]
    fn straight_corridor() {
        let path = NavGrid::open(10, 1).cell_path(c(0, 0), c(9, 0));
        assert_eq!(path, (0..10).map(|x| c(x, 0)).collect::<Vec<_>>());
    }

    #[test]
    fn diagonals_are_used() {
        let path = NavGrid::open(5, 5).cell_path(c(0, 0), c(4, 4));
        assert_eq!(path, (0..5).map(|i| c(i, i)).collect::<Vec<_>>());
    }

    #[test]
    fn no_corner_cutting() {
        let g = grid(&[".#", ".."]);
        assert_eq!(
            g.cell_path(c(0, 0), c(1, 1)),
            vec![c(0, 0), c(0, 1), c(1, 1)]
        );
    }

    #[test]
    fn blocked_goal_uses_the_nearest_walkable_cell() {
        let g = grid(&["...", ".#.", "..."]);
        assert_eq!(g.nearest_walkable(c(1, 1)), c(1, 0)); // four cells tie: lowest row wins
        assert_eq!(g.nearest_walkable(c(2, 2)), c(2, 2));
        assert_eq!(g.nearest_walkable(c(u32::MAX, u32::MAX)), c(2, 2));
        assert_eq!(g.cell_path(c(0, 0), c(1, 1)).last(), Some(&c(1, 0)));
    }

    #[test]
    fn unreachable_goal_ends_at_the_closest_reachable_cell() {
        let g = grid(&["..#.."]);
        assert_eq!(g.cell_path(c(0, 0), c(4, 0)), vec![c(0, 0), c(1, 0)]);
    }

    #[test]
    fn start_equals_goal() {
        assert_eq!(
            NavGrid::open(3, 3).cell_path(c(1, 1), c(1, 1)),
            vec![c(1, 1)]
        );
    }

    #[test]
    #[should_panic(expected = "start")]
    fn blocked_start_is_rejected() {
        grid(&["#."]).cell_path(c(0, 0), c(1, 0));
    }

    #[test]
    #[should_panic(expected = "start")]
    fn start_outside_the_grid_is_rejected() {
        NavGrid::open(2, 2).cell_path(c(5, 5), c(0, 0));
    }

    #[test]
    fn worst_case_on_the_largest_grid_terminates() {
        let row: String = (0..256).map(|x| if x == 128 { '#' } else { '.' }).collect();
        let rows = vec![row.as_str(); 256];
        let g = grid(&rows);
        assert_eq!(g.cell_path(c(0, 0), c(255, 255)).last(), Some(&c(127, 255)));
    }

    #[test]
    fn paths_are_made_of_valid_steps() {
        let g = random_grid(11, 32, 32, 30);
        let mut rng = XorShift(0xa57a);
        let mut pick = || c((rng.next_u64() % 32) as u32, (rng.next_u64() % 32) as u32);
        let mut checked = 0;
        while checked < 200 {
            let (start, goal) = (pick(), pick());
            if !g.is_walkable(start) {
                continue;
            }
            checked += 1;
            let path = g.cell_path(start, goal);
            assert_eq!(path[0], start);
            for w in path.windows(2) {
                let (a, b) = (w[0], w[1]);
                assert!(a.col.abs_diff(b.col) <= 1 && a.row.abs_diff(b.row) <= 1 && a != b);
                assert!(g.is_walkable(b));
                if a.col != b.col && a.row != b.row {
                    assert!(g.is_walkable(c(b.col, a.row)) && g.is_walkable(c(a.col, b.row)));
                }
            }
        }
    }

    /// Cheapest cost from `start` to every cell (u32::MAX if unreachable), same movement rules.
    fn dijkstra(g: &NavGrid, start: Cell) -> Vec<u32> {
        let w = g.width();
        let mut dist = vec![u32::MAX; (w * g.height()) as usize];
        let mut queue = BTreeSet::new();
        dist[(start.row * w + start.col) as usize] = 0;
        queue.insert((0, start.col, start.row));
        while let Some((d, col, row)) = queue.pop_first() {
            let at = c(col, row);
            for (dc, dr) in [
                (0i64, -1i64),
                (1, 0),
                (0, 1),
                (-1, 0),
                (1, -1),
                (1, 1),
                (-1, 1),
                (-1, -1),
            ] {
                let (nc, nr) = (col as i64 + dc, row as i64 + dr);
                if nc < 0 || nr < 0 || nc >= w as i64 || nr >= g.height() as i64 {
                    continue;
                }
                let next = c(nc as u32, nr as u32);
                let corners_ok =
                    g.is_walkable(c(next.col, at.row)) && g.is_walkable(c(at.col, next.row));
                if !g.is_walkable(next) || (dc != 0 && dr != 0 && !corners_ok) {
                    continue;
                }
                let nd = d + step_cost(at, next);
                let slot = &mut dist[(next.row * w + next.col) as usize];
                if nd < *slot {
                    *slot = nd;
                    queue.insert((nd, next.col, next.row));
                }
            }
        }
        dist
    }

    #[test]
    fn path_cost_equals_dijkstra_cost() {
        let g = random_grid(5, 16, 16, 30);
        let mut rng = XorShift(0xd135);
        let mut pick = || c((rng.next_u64() % 16) as u32, (rng.next_u64() % 16) as u32);
        let mut compared = 0;
        while compared < 100 {
            let (start, goal) = (pick(), pick());
            if !g.is_walkable(start) || !g.is_walkable(goal) {
                continue;
            }
            let expected = dijkstra(&g, start)[(goal.row * 16 + goal.col) as usize];
            if expected == u32::MAX {
                continue;
            }
            compared += 1;
            let path = g.cell_path(start, goal);
            assert_eq!(path.last(), Some(&goal));
            let cost: u32 = path.windows(2).map(|w| step_cost(w[0], w[1])).sum();
            assert_eq!(cost, expected, "{start:?} -> {goal:?}");
        }
    }

    #[test]
    fn open_field_is_one_straight_leg() {
        let g = NavGrid::open(16, 16);
        assert_eq!(g.find_path(v(10, 10), v(900, 500)), vec![v(900, 500)]);
    }

    #[test]
    fn the_target_is_clamped_into_the_grid() {
        assert_eq!(
            NavGrid::open(16, 16).find_path(v(10, 10), v(5000, -5000)),
            vec![v(1024, 0)]
        );
    }

    #[test]
    fn the_path_bends_around_a_wall_and_is_smoothed() {
        let g = grid(&["......", "..#...", "..#...", "......"]);
        let (from, to) = (v(32, 160), v(352, 160));
        let path = g.find_path(from, to);
        assert_eq!(*path.last().unwrap(), to);
        assert!(path.len() >= 2);
        assert!(path.len() < g.cell_path(g.cell_of(from), g.cell_of(to)).len() - 1);
        let mut anchor = from;
        for p in path {
            assert!(g.line_of_sight(anchor, p));
            anchor = p;
        }
    }

    #[test]
    fn a_target_inside_a_wall_goes_to_the_nearest_walkable_cell_center() {
        let g = grid(&["...", ".#.", "..."]);
        assert_eq!(
            *g.find_path(v(32, 32), v(96, 96)).last().unwrap(),
            v(96, 32)
        );
    }

    #[test]
    fn an_unreachable_target_ends_at_the_closest_reachable_cell_center() {
        let g = grid(&["..#.."]);
        assert_eq!(g.find_path(v(32, 32), v(300, 32)), vec![v(96, 32)]);
    }

    #[test]
    fn extreme_targets_do_not_panic() {
        let g = grid(&["..#..", "....."]);
        let t = Vec2::new(Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
        let path = g.find_path(v(32, 32), t);
        assert!(g.is_walkable(g.cell_of(*path.last().unwrap())));
    }

    #[test]
    #[should_panic(expected = "blocked")]
    fn starting_on_a_blocked_cell_is_rejected() {
        grid(&["#."]).find_path(v(32, 32), v(96, 32));
    }

    #[test]
    fn every_leg_has_line_of_sight_on_random_maps() {
        let g = random_grid(21, 32, 32, 30);
        let mut rng = XorShift(0x5e9);
        let mut coord = || Fixed::from_raw((rng.next_u64() % (2048u64 << 32)) as i64);
        let mut checked = 0;
        while checked < 200 {
            let from = Vec2::new(coord(), coord());
            let to = Vec2::new(coord(), coord());
            if !g.is_walkable(g.cell_of(from)) {
                continue;
            }
            checked += 1;
            let path = g.find_path(from, to);
            let mut anchor = from;
            for p in &path {
                assert!(g.line_of_sight(anchor, *p), "{anchor:?} -> {p:?}");
                anchor = *p;
            }
            assert!(g.is_walkable(g.cell_of(anchor)));
        }
    }
}
