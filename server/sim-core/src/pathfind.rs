//! A* over the cells of a `NavGrid`: integer costs only, ties never depend on insertion order.

use crate::navgrid::{Cell, NavGrid};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Neighbour order: N, E, S, W, NE, SE, SW, NW as (dcol, drow).
#[allow(dead_code)] // used by Task 4/5; remove when they land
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

#[allow(dead_code)] // used by Task 4/5; remove when they land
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
}
