# Map and Pathfinding (A2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Champions walk around walls instead of straight through them, on a walkability grid loaded from a text map file, and they cannot overlap each other.

**Architecture:** `sim-core` gets a `NavGrid` (a grid of 64-unit cells, each walkable or blocked) that parses a small text format. Pathfinding is A* on the cells, then smoothing into a few straight legs checked by an exact line-of-sight test. `World` keeps, per champion, the current waypoint (`move_target`) plus the remaining ones (`path`). Collision stops a champion's step when it would end closer than two radii to another champion. `sim-core` stays pure: it parses text it is given and never reads files.

**Tech Stack:** Rust stable, standard library only (no new dependency).

**Spec:** `docs/server-roadmap.md` (phase A2) and `README.md` ("Principles to follow" 3, "`content/`").

## Decisions

Pinned here so nobody has to guess. Amir and Badr confirm them before Task 1.

| # | Decision | Why |
|---|---|---|
| D1 | A grid of 64-unit cells, not a navmesh. Largest map: 256 × 256 cells (`MAX_MAP_SIZE` 16 384 / 64). | Simple, exact in integers, enough for a MOBA (roadmap recommendation). |
| D2 | A*: 8 directions, costs 10 (straight) and 14 (diagonal), octile heuristic `10*max(dx,dy) + 4*min(dx,dy)`, no diagonal step when either side cell is blocked. | Integer costs, no floats, same result on every machine. |
| D3 | Smoothing: walk the cell path forward and keep a waypoint only when the next point is no longer visible. Visibility is the exact `line_of_sight` of Task 2. | Few waypoints, never crosses a wall. |
| D4 | Target on a blocked cell: use the nearest walkable cell. Target that cannot be reached: go to the reachable cell closest to it. | The champion always does something sensible, never "nothing happens". |
| D5 | Walls treat a champion as a point (cell-level walkability). The radius only matters for champion-to-champion collision. | Simplest rule that works with 64-unit cells. |
| D6 | Collision by blocking, no pushing: champions move in ascending id order; a step is cancelled if it ends closer than `2 * champion_radius` to another champion **and** closer than before. | Never pushes anyone into a wall, no sqrt, easy to explain. Known limit: two champions meeting head-on in a corridor get stuck. |
| D7 | The map size comes from the grid. `MatchConfig.map_size` is removed and replaced by `MatchConfig.nav`. | One source of truth. |
| D8 | Map file: plain text, format in Task 1. | Readable in git diffs; the Unity export can write it without a library. |

## Global Constraints

- `sim-core` rules from `server/sim-core/src/lib.rs` still hold: standard library only, no `f32`/`f64`, no `HashMap`/`HashSet` (use `BTreeMap`/`BTreeSet`; `BinaryHeap` is fine), no clock, no threads, no I/O, no `unsafe`. Tests follow the same rules (clippy runs on them).
- Fixed point is Q32.32 in an `i64`: overflow panics. Where a product of raw values could overflow `i64`, widen to `i128`.
- Cell size is 64 units. A grid has 1 to 256 cells per axis (`MAX_MAP_SIZE` stays 16 384).
- Hostile input must never panic or hang: map text, command targets (any raw `i64`), duplicate or overlapping spawns.
- Same results on macOS and Linux, debug and release.
- **Done check** before every commit, from `server/`:
  `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  Run `cargo test --workspace --release` as well before the last commit of Tasks 5, 6 and 7.
- Commit messages in English. Branch `feature/map-pathfinding`, one PR, reviewed by Amir.

## Review Focus

1. **A champion is never inside a blocked cell**, at any tick, whatever the commands. Test: random commands on a random map (Task 5, rerun in Task 6).
2. **Odd targets:** inside a wall, unreachable, outside the map, `i64::MIN`/`i64::MAX` raw values. No panic, deterministic result. Tests: Tasks 3, 4, 5.
3. **Worst-case search on a 256 × 256 map** (target unreachable, so every reachable cell is explored) finishes and returns the closest cell. Test: Task 3.
4. **Garbage map files** (truncated, huge sizes, wrong characters) return an error, never panic, never allocate from an unchecked size. Test: Task 1.
5. **Two champions on the same spawn point, same target, or head-on** in a corridor: nobody ends in a wall, nothing panics, running the same replay twice gives the same checksum. Tests: Tasks 5, 6, 7.

## File Structure

| Path | Responsibility |
|---|---|
| `server/sim-core/src/navgrid.rs` (new) | `NavGrid`, `Cell`, `MapError`, text parser, cell/point conversions, test helpers |
| `server/sim-core/src/sightline.rs` (new) | `NavGrid::line_of_sight` |
| `server/sim-core/src/pathfind.rs` (new) | nearest walkable cell, A* on cells, `NavGrid::find_path` (A* + smoothing) |
| `server/sim-core/src/world.rs` | `MatchConfig` (nav, radius), champion waypoints, collision |
| `server/sim-core/src/vec2.rs` | `distance_squared` |
| `server/sim-core/src/checksum.rs` | hash the waypoint list |
| `server/sim-core/tests/golden.rs` | A1 scenario migrated, new obstacle scenario |
| `server/sim-core/tests/map_file.rs` (new) | the real map file parses and behaves |
| `content/map/proving-ground.map`, `content/map/README.md` (new) | first map and the format description |
| `.github/workflows/server.yml`, `README.md`, `docs/server-roadmap.md` | CI trigger on map files, docs |

---

### Task 1: NavGrid and the map text format

**Files:**
- Create: `server/sim-core/src/navgrid.rs`
- Modify: `server/sim-core/src/lib.rs` (`mod navgrid;` and export `Cell`, `MapError`, `NavGrid`, `CELL_SIZE`)

**Interfaces:**
- Produces:
  ```rust
  pub const CELL_SIZE: i32 = 64;
  pub const MAX_CELLS_PER_AXIS: u32 = 256; // = MAX_MAP_SIZE / CELL_SIZE, checked by a const assert
  #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
  pub struct Cell { pub col: u32, pub row: u32 }
  impl Cell { pub const fn new(col: u32, row: u32) -> Cell }
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct NavGrid { /* width, height, row-major blocked flags */ }
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub enum MapError { /* one variant per kind of failure, with the line number where useful */ }
  // MapError also implements Display and std::error::Error.
  impl NavGrid {
      pub fn open(width: u32, height: u32) -> NavGrid;          // all walkable; panics with "cells" if outside 1..=256
      pub fn parse(text: &str) -> Result<NavGrid, MapError>;
      pub fn width(&self) -> u32;                                // in cells
      pub fn height(&self) -> u32;
      pub fn size(&self) -> Vec2;                                // in units: width * 64, height * 64
      pub fn is_walkable(&self, cell: Cell) -> bool;             // false outside the grid
      pub fn cell_of(&self, p: Vec2) -> Cell;                    // half-open cells, clamped into the grid
      pub fn center_of(&self, cell: Cell) -> Vec2;
  }
  // #[cfg(test)] pub(crate) mod test_support in navgrid.rs, used by Tasks 2 to 6:
  //   pub fn grid(rows: &[&str]) -> NavGrid   // '.' walkable, '#' blocked; panics on bad input
  //   pub struct XorShift(pub u64) with pub fn next_u64(&mut self) -> u64   // standard xorshift64
  //   pub fn random_grid(seed: u64, width: u32, height: u32, blocked_percent: u32) -> NavGrid  // cell (0,0) always walkable
  ```

**Map format** (D8). Also copied into `content/map/README.md` in Task 7:
```
fucklol-map 1
cell 64
size <width> <height>
<height rows, each exactly <width> characters: '.' walkable, '#' blocked>
```
Exactly three header lines, single spaces, then exactly `height` rows. The version must be 1 and the cell size 64. Row 0 is the first row after the header and covers y from 0 to 64; column 0 is the leftmost character and covers x from 0 to 64. `\n` or `\r\n` line endings, trailing newline optional, any other extra line is an error. Width and height are 1 to 256. At least one cell must be walkable. A cell covers `[x0, x0+64) × [y0, y0+64)`: a point exactly on a border belongs to the cell on its positive side, except the grid's far edge, which belongs to the last cell.

- [ ] **Step 1: Write the failing tests** in `navgrid.rs`

```rust
#[test]
fn parses_a_small_map() {
    let g = NavGrid::parse("fucklol-map 1\ncell 64\nsize 3 2\n.#.\n...\n").unwrap();
    assert_eq!((g.width(), g.height()), (3, 2));
    assert_eq!(g.size(), v(192, 128));
    assert!(g.is_walkable(Cell::new(0, 0)) && !g.is_walkable(Cell::new(1, 0)));
    assert!(g.is_walkable(Cell::new(1, 1)));
}

#[test]
fn crlf_and_missing_final_newline_are_accepted() {
    assert!(NavGrid::parse("fucklol-map 1\r\ncell 64\r\nsize 2 1\r\n..").is_ok());
}

#[test]
fn cells_outside_the_grid_are_not_walkable() {
    let g = NavGrid::open(2, 2);
    for cell in [Cell::new(2, 0), Cell::new(0, 2), Cell::new(u32::MAX, u32::MAX)] {
        assert!(!g.is_walkable(cell));
    }
}

#[test]
fn cell_of_is_half_open_and_clamped() {
    let g = NavGrid::open(4, 2); // 256 x 128 units
    assert_eq!(g.cell_of(v(0, 0)), Cell::new(0, 0));
    assert_eq!(g.cell_of(v(64, 63)), Cell::new(1, 0));
    let just_below = Vec2::new(Fixed::from_raw((64_i64 << 32) - 1), Fixed::ZERO);
    assert_eq!(g.cell_of(just_below), Cell::new(0, 0));
    assert_eq!(g.cell_of(v(256, 128)), Cell::new(3, 1)); // far edge belongs to the last cell
    let extreme = Vec2::new(Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
    assert_eq!(g.cell_of(extreme), Cell::new(0, 1));
    assert_eq!(g.center_of(Cell::new(1, 0)), v(96, 32));
}

#[test]
#[should_panic(expected = "cells")]
fn open_rejects_more_than_256_cells_per_axis() {
    let _ = NavGrid::open(257, 1);
}

#[test]
fn malformed_maps_are_rejected() {
    const H: &str = "fucklol-map 1\ncell 64\n";
    let bad = [
        String::new(),
        "fucklol-map 2\ncell 64\nsize 1 1\n.\n".into(),
        "fucklol-map 1\ncell 32\nsize 1 1\n.\n".into(),
        format!("{H}size 0 1\n"),
        format!("{H}size 257 1\n.\n"),
        format!("{H}size 1 257\n.\n"),
        format!("{H}size 4294967296 1\n.\n"),
        format!("{H}size 99999999999999999999 1\n.\n"),
        format!("{H}size -1 1\n.\n"),
        format!("{H}size 1 1 1\n.\n"),
        format!("{H}size 2 2\n..\n"),         // missing row
        format!("{H}size 2 1\n.\n"),          // short row
        format!("{H}size 2 1\n...\n"),        // long row
        format!("{H}size 2 1\n.x\n"),         // unknown character
        format!("{H}size 2 1\n..\n..\n"),     // extra row
        format!("{H}size 2 1\n..\ntrailing\n"),
        format!("{H}size 1 1\n#\n"),          // nothing walkable
    ];
    for text in &bad {
        assert!(NavGrid::parse(text).is_err(), "accepted: {text:?}");
    }
}

#[test]
fn parse_never_panics_on_truncated_or_random_input() {
    let valid = "fucklol-map 1\ncell 64\nsize 3 2\n.#.\n...\n";
    for end in 0..=valid.len() {
        let _ = NavGrid::parse(&valid[..end]);
    }
    let mut rng = XorShift(0x5eed);
    for _ in 0..1000 {
        let bytes: Vec<u8> = (0..rng.next_u64() % 64).map(|_| rng.next_u64() as u8).collect();
        let _ = NavGrid::parse(&String::from_utf8_lossy(&bytes));
    }
}
```

- [ ] **Step 2: Run to verify they fail**
  Run: `cd server && cargo test -p sim-core navgrid` — Expected: does not compile (`NavGrid` not defined).

- [ ] **Step 3: Implement** the interface above in `navgrid.rs`. Check sizes and the version/cell values before allocating anything; parse numbers with `str::parse::<u32>` so overflow and signs become errors. For `cell_of`, clamp the raw value to `0..=size` first, then divide, so extreme inputs cannot overflow. Write `test_support` as part of this step.

- [ ] **Step 4: Run** `cd server && cargo test -p sim-core navgrid` — Expected: all pass. Then the Done check.

- [ ] **Step 5: Commit** `Add NavGrid and its map text format`

---

### Task 2: Line of sight

**Files:**
- Create: `server/sim-core/src/sightline.rs` (an `impl NavGrid` block), tests inside it
- Modify: `server/sim-core/src/lib.rs` (`mod sightline;`)

**Interfaces:**
- Consumes: `NavGrid`, `Cell`, `cell_of`, `is_walkable`, `test_support::{grid, random_grid, XorShift}`
- Produces: `pub fn line_of_sight(&self, a: Vec2, b: Vec2) -> bool` on `NavGrid`

**Rule:** both points are first clamped into the grid area. Walk the cells the segment `a→b` passes through, from `cell_of(a)` to `cell_of(b)`, using the half-open cells of Task 1. Each step goes to an orthogonal neighbour. When the segment passes exactly through a cell corner, the walk steps diagonally and **both** orthogonal neighbours of that corner must also be walkable (no corner cutting, same as A*). The result is true only if every cell on the walk, start and end included, is walkable.

- [ ] **Step 1: Write the failing tests** (`v(x,y)` is the `test_support` helper from `world.rs`)

```rust
#[test] fn open_grid_sees_everywhere()      // open(16,16): corner to corner, and a == b, are true
#[test] fn a_wall_blocks_the_view() {
    let g = grid(&["..#..", "..#..", "..#.."]);
    assert!(g.line_of_sight(v(32, 32), v(100, 32)));   // stays left of the wall
    assert!(!g.line_of_sight(v(32, 32), v(200, 32)));  // crosses column 2
}
#[test] fn a_diagonal_through_a_corner_needs_both_side_cells() {
    // (32,32) -> (96,96) passes exactly through the vertex (64,64)
    assert!(!grid(&[".#", "#."]).line_of_sight(v(32, 32), v(96, 96)));
    assert!(!grid(&[".#", ".."]).line_of_sight(v(32, 32), v(96, 96)));
    assert!(!grid(&["..", "#."]).line_of_sight(v(32, 32), v(96, 96)));
    assert!(grid(&["..", ".."]).line_of_sight(v(32, 32), v(96, 96)));
}
#[test] fn running_along_a_cell_border_belongs_to_the_positive_side_cell() {
    let g = grid(&["#.", "#."]);                        // segment on x = 64 stays in column 1
    assert!(g.line_of_sight(v(64, 10), v(64, 100)));
}
#[test] fn blocked_start_or_end_cell_is_not_visible() {
    let g = grid(&["#.."]);
    assert!(!g.line_of_sight(v(32, 32), v(96, 32)));
    assert!(!g.line_of_sight(v(96, 32), v(32, 32)));
    assert!(!g.line_of_sight(v(32, 32), v(32, 32)));
}
#[test] fn points_outside_the_grid_are_clamped_not_fatal() {
    let g = NavGrid::open(4, 4);
    assert!(g.line_of_sight(v(-100, -100), v(100_000, 100_000)));
    let (lo, hi) = (Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
    assert!(g.line_of_sight(Vec2::new(lo, hi), Vec2::new(hi, lo)));
}
#[test] fn line_of_sight_is_symmetric() {
    // random_grid(7, 16, 16, 25); 2000 point pairs with coordinates drawn from {0, 16, 32, ..., 1024}
    // (many hit cell corners exactly); assert los(a, b) == los(b, a) for every pair.
}
```

- [ ] **Step 2: Run to verify they fail:** `cd server && cargo test -p sim-core sightline` — Expected: does not compile.

- [ ] **Step 3: Implement** `NavGrid::line_of_sight`. It must visit only the cells the segment touches (cost proportional to the segment length, not the grid area) and be exact: compare crossing positions with `i128` cross-multiplication on raw values, no division, no sampling.

- [ ] **Step 4: Run** the filter above, then the Done check — Expected: pass.

- [ ] **Step 5: Commit** `Add exact grid line of sight`

---

### Task 3: A* on cells

**Files:**
- Create: `server/sim-core/src/pathfind.rs` (an `impl NavGrid` block), tests inside it
- Modify: `server/sim-core/src/lib.rs` (`mod pathfind;`)

**Interfaces:**
- Consumes: `NavGrid`, `Cell`, `is_walkable`, `test_support::{grid, random_grid, XorShift}`
- Produces:
  ```rust
  impl NavGrid {
      /// The walkable cell closest to `cell` (squared distance between cell indices),
      /// `cell` itself if walkable. Ties: lowest row, then lowest column.
      pub(crate) fn nearest_walkable(&self, cell: Cell) -> Cell;
      /// Cells from `start` to the cell reached, both included. Panics with "start" if `start` is blocked.
      pub(crate) fn cell_path(&self, start: Cell, goal: Cell) -> Vec<Cell>;
  }
  ```

**Rules (D2, D4):** neighbour order N (row − 1), E, S, W, NE, SE, SW, NW. Open list ordered by `(f, h, cell index)` with `index = row * width + col`, so ties never depend on insertion order. A neighbour replaces a known cost only when strictly cheaper. If `goal` is blocked, use `nearest_walkable(goal)` instead. If the goal cannot be reached, return the path to the reachable cell with the lowest `h` to the goal (ties: lowest `g`, then lowest index). If `start` is the best cell, return `vec![start]`.

- [ ] **Step 1: Write the failing tests** (`c(col,row)` = `Cell::new`)

```rust
#[test] fn straight_corridor()                   // open(10,1): (0,0) -> (9,0) is the 10 cells in order
#[test] fn diagonals_are_used()                  // open(5,5): (0,0) -> (4,4) is exactly 5 cells, all on the diagonal
#[test] fn no_corner_cutting() {
    let g = grid(&[".#", ".."]);
    assert_eq!(g.cell_path(c(0, 0), c(1, 1)), vec![c(0, 0), c(0, 1), c(1, 1)]);
}
#[test] fn blocked_goal_uses_the_nearest_walkable_cell() {
    let g = grid(&["...", ".#.", "..."]);
    assert_eq!(g.nearest_walkable(c(1, 1)), c(1, 0));   // four cells tie at distance 1: lowest row wins
    assert_eq!(g.nearest_walkable(c(2, 2)), c(2, 2));
}
#[test] fn unreachable_goal_ends_at_the_closest_reachable_cell() {
    let g = grid(&["..#.."]);
    assert_eq!(g.cell_path(c(0, 0), c(4, 0)), vec![c(0, 0), c(1, 0)]);
}
#[test] fn start_equals_goal() { /* open(3,3): cell_path(c(1,1), c(1,1)) == vec![c(1,1)] */ }
#[test] #[should_panic(expected = "start")] fn blocked_start_is_rejected() { /* grid(&["#."]) */ }
#[test] fn worst_case_on_the_largest_grid_terminates() {
    // 256 x 256, column 128 fully blocked; every cell left of it gets explored
    // cell_path(c(0,0), c(255,255)).last() == Some(&c(127, 255))
}
#[test] fn paths_are_made_of_valid_steps() {
    // random_grid(11, 32, 32, 30); 200 random (start, goal) pairs with a walkable start:
    // path[0] == start; every step moves to one of the 8 neighbours; every cell walkable;
    // a diagonal step has both side cells walkable.
}
#[test] fn path_cost_equals_dijkstra_cost() {
    // random_grid(5, 16, 16, 30), 100 random reachable pairs. Compare the summed step costs
    // (10 straight, 14 diagonal) of cell_path with a plain Dijkstra written in the test
    // (BTreeSet as priority queue; same movement rules).
}
```

- [ ] **Step 2: Run to verify they fail:** `cd server && cargo test -p sim-core pathfind` — Expected: does not compile.

- [ ] **Step 3: Implement** both functions. Hint: `BinaryHeap<Reverse<(u32, u32, u32)>>`, a `g: Vec<u32>` filled with `u32::MAX`, a `parent: Vec<u32>`, and skip stale heap entries. Brute force is acceptable for `nearest_walkable`.

- [ ] **Step 4: Run** the filter above, then the Done check — Expected: pass.

- [ ] **Step 5: Commit** `Add A* on grid cells`

---

### Task 4: Smoothed path in world units

**Files:**
- Modify: `server/sim-core/src/pathfind.rs`

**Interfaces:**
- Consumes: `cell_path`, `nearest_walkable`, `line_of_sight`, `cell_of`, `center_of`, `size`
- Produces: `pub fn find_path(&self, from: Vec2, to: Vec2) -> Vec<Vec2>` on `NavGrid`. Never empty, ordered from the first waypoint to the destination. Panics with "blocked" if `from` is on a blocked cell.

**Rules (D3, D4):**
1. `to` is clamped into the grid area, `goal = cell_of(to)`, `cells = cell_path(cell_of(from), goal)`.
2. Destination point: the clamped `to` if `goal` is walkable and `cells` ends on it; otherwise `center_of(cells.last())`.
3. Candidates are `center_of(cells[1])` … `center_of(cells[n-2])`, then the destination point (just the destination if `cells` has one cell).
4. Smoothing, forward scan: anchor = `from`. For each candidate in order, if the anchor sees it, remember it as pending; otherwise output the pending candidate, make it the new anchor, and make the current candidate the pending one (it is next to the previous candidate, so the new anchor always sees it). At the end output the destination.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn open_field_is_one_straight_leg() {
    let g = NavGrid::open(16, 16);
    assert_eq!(g.find_path(v(10, 10), v(900, 500)), vec![v(900, 500)]);
}
#[test] fn the_target_is_clamped_into_the_grid() {
    assert_eq!(NavGrid::open(16, 16).find_path(v(10, 10), v(5000, -5000)), vec![v(1024, 0)]);
}
#[test] fn the_path_bends_around_a_wall_and_is_smoothed() {
    let g = grid(&["......", "..#...", "..#...", "......"]);
    let (from, to) = (v(32, 160), v(352, 160));
    let path = g.find_path(from, to);
    assert_eq!(*path.last().unwrap(), to);
    assert!(path.len() >= 2);
    assert!(path.len() < g.cell_path(g.cell_of(from), g.cell_of(to)).len() - 1);
    let mut anchor = from;
    for p in path { assert!(g.line_of_sight(anchor, p)); anchor = p; }
}
#[test] fn a_target_inside_a_wall_goes_to_the_nearest_walkable_cell_center() {
    let g = grid(&["...", ".#.", "..."]);
    assert_eq!(*g.find_path(v(32, 32), v(96, 96)).last().unwrap(), v(96, 32));
}
#[test] fn an_unreachable_target_ends_at_the_closest_reachable_cell_center() {
    let g = grid(&["..#.."]);
    assert_eq!(g.find_path(v(32, 32), v(300, 32)), vec![v(96, 32)]);
}
#[test] fn extreme_targets_do_not_panic() {
    let g = grid(&["..#..", "....."]);
    let t = Vec2::new(Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
    let path = g.find_path(v(32, 32), t);
    assert!(g.is_walkable(g.cell_of(*path.last().unwrap())));
}
#[test] #[should_panic(expected = "blocked")] fn starting_on_a_blocked_cell_is_rejected() { /* grid(&["#."]) */ }
#[test] fn every_leg_has_line_of_sight_on_random_maps() {
    // random_grid(21, 32, 32, 30); 200 random pairs (walkable from, any to inside 0..2048):
    // consecutive points from `from` to the end all see each other; the last point is on a walkable cell.
}
```

- [ ] **Step 2: Run to verify they fail:** `cd server && cargo test -p sim-core pathfind` — Expected: does not compile.

- [ ] **Step 3: Implement** `find_path` following the four rules.

- [ ] **Step 4: Run** `cd server && cargo test -p sim-core pathfind`, then the Done check — Expected: pass.

- [ ] **Step 5: Commit** `Add smoothed pathfinding in world units`

---

### Task 5: Champions follow paths around walls

**Files:**
- Modify: `server/sim-core/src/world.rs`, `server/sim-core/src/checksum.rs`, `server/sim-core/tests/golden.rs`, `server/sim-core/src/lib.rs` (no new export needed)

**Interfaces:**
- Consumes: `NavGrid::{open, find_path, cell_of, is_walkable, size}`
- Produces:
  - `MatchConfig { seed: u64, nav: NavGrid, champion_speed: Fixed, players: Vec<PlayerSpawn> }` (`map_size` is gone)
  - `Champion` gets `pub path: Vec<Vec2>`: waypoints after `move_target`, next first. Invariant: `path` non-empty implies `move_target` is `Some`. `move_target` is now the waypoint being walked to.
  - `World::nav(&self) -> &NavGrid`

**Behavior:**
- `World::new`: map size = `nav.size()`. Each spawn is clamped to the map, then must be on a walkable cell, else panic containing "blocked". The old "map size" assertion is deleted: the grid size limit now lives in `NavGrid`.
- `MoveTo(t)`: clamp `t` to the map, `let mut leg = nav.find_path(position, t)`, `move_target = Some(leg.remove(0))`, `path = leg`.
- `Stop`: clears both.
- Movement: unchanged, but when `position == move_target`, take the next waypoint from `path`, or `None` if there is none. Leftover movement at a waypoint is not carried over.
- Checksum: after the `move_target` bytes, add `path.len()` as `u32` little-endian, then each waypoint's `x` and `y` raw `i64` little-endian.

- [ ] **Step 1: Migrate the existing tests so they compile and keep their meaning.**
  - `test_support::config()`: `nav: NavGrid::open(16, 16)` (1024 × 1024 units). In the tests that expected `1000` as the map edge, expect `1024`: `targets_are_clamped_to_the_map` and `extreme_raw_targets_are_clamped_without_panicking` now expect `Some(v(0, 1024))`.
  - `hostile_corner_target_on_the_largest_map_does_not_overflow`: `nav: NavGrid::open(256, 256)`, and compare against `MAX_MAP_SIZE`.
  - Delete `oversized_maps_are_rejected` (Task 1 covers it).
  - `tests/golden.rs`: `nav: NavGrid::open(219, 219)` (14 016 units) instead of `map_size: v(14_000, 14_000)`. The out-of-map command at tick 90 is now clamped to (14 016, 0).

- [ ] **Step 2: Write the new failing tests** in `world.rs`

```rust
#[test]
fn an_open_field_walks_exactly_like_before() {
    let mut w = World::new(&config());
    let target = v(900, 600);
    w.step(&[(1, Command::MoveTo(target))]);
    let mut before = v(0, 0);
    for _ in 0..200 {
        let now = w.champion_of(1).unwrap().position;
        assert_eq!(now, before.move_towards(target, Fixed::from_int(10)));
        if now == target { break; }
        before = now;
        w.step(&[]);
    }
    assert_eq!(w.champion_of(1).unwrap().position, target);
}

#[test]
fn a_champion_walks_around_a_wall_and_arrives() {
    // grid(&["....#...", "....#...", "........"]), speed 300, player 1 spawns on center_of(Cell::new(0,0)),
    // MoveTo(center_of(Cell::new(7,0))). Every tick (up to 200): the champion's cell is walkable.
    // After the run: position == target, move_target == None, path is empty.
}

#[test]
fn an_unreachable_target_stops_at_the_closest_reachable_cell() {
    // grid(&["..#.."), player on center (0,0), MoveTo(v(300, 32)); after 60 ticks position == v(96, 32), move_target None.
}

#[test]
fn stop_clears_the_waypoints() {
    // wall map where the path has at least two waypoints; MoveTo, step once, Stop:
    // move_target == None && path.is_empty()
}

#[test]
#[should_panic(expected = "blocked")]
fn spawning_on_a_blocked_cell_is_rejected() { /* grid(&["#."]) with a player on center_of(Cell::new(0,0)) */ }

#[test]
fn random_commands_never_put_a_champion_in_a_wall() {
    // random_grid(3, 16, 16, 30); 3 players on the first three walkable cells (row-major).
    // 2000 ticks; at each tick every player gets a MoveTo with probability 1/20 to a random raw point
    // (including i64::MIN / i64::MAX coordinates) or a Stop with probability 1/40 (XorShift(99)).
    // After every step each champion's cell is walkable. Run twice: the final checksums are equal.
}
```
In `checksum.rs` add `checksum_covers_the_waypoint_list`: two worlds whose champions differ only in `path` (set through the `pub(crate)` fields) have different checksums.

- [ ] **Step 3: Run to verify they fail:** `cd server && cargo test -p sim-core` — Expected: does not compile, then failures in the new tests.

- [ ] **Step 4: Implement** the behavior above in `world.rs` and `checksum.rs`. Update the doc comment on `checksum` ("map comes from the config and is not hashed").

- [ ] **Step 5: Re-pin the golden values.** Run `cd server && cargo test -p sim-core --test golden`. Both tests fail because the checksum encoding changed (it now hashes waypoints) and the map is 14 016 units. Before accepting the new numbers, confirm `an_open_field_walks_exactly_like_before` passes: it is the proof that open-field movement did not change. Copy the new values into `GOLDEN_CHECKSUM` and `GOLDEN_TRAIL`.

- [ ] **Step 6: Run** the Done check and `cargo test --workspace --release` — Expected: pass.

- [ ] **Step 7: Commit** `Make champions follow smoothed paths around walls`. The message must explain the golden change: the checksum now hashes waypoints and the golden map is 14 016 units wide.

---

### Task 6: Champion collision

**Files:**
- Modify: `server/sim-core/src/world.rs`, `server/sim-core/src/vec2.rs`, `server/sim-core/tests/golden.rs`

**Interfaces:**
- Consumes: Task 5's `World::step` and `MatchConfig`
- Produces:
  - `MatchConfig` gets `pub champion_radius: Fixed` (units). `World::new` panics with "champion radius" unless `0 < radius <= 32` (half a cell).
  - `Vec2::distance_squared(self, other: Vec2) -> Fixed`, and `length()` reuses a squared form.

**Rule (D6):** in `step`, for each champion with a `move_target`, in ascending id order: `next = position.move_towards(move_target, speed_per_tick)`. For every other champion `o` at its current position (lower ids have already moved this tick, higher ids have not): the step is cancelled if `distance_squared(next, o) < (2 * radius)²` **and** `distance_squared(next, o) < distance_squared(position, o)`. A cancelled step leaves position, `move_target` and `path` untouched. Everything else (arrival, taking the next waypoint) is unchanged.

- [ ] **Step 1: Write the failing tests** (radius 30 in `test_support::config()`, so the minimum gap is 60)

```rust
#[test]
fn champions_cannot_walk_through_each_other() {
    // open(16,16); player 1 on (100,500), player 2 on (400,500) with no command;
    // player 1 MoveTo(v(700,500)); after 100 ticks:
    // player 1 position == v(340,500) and move_target == Some(v(700,500))
}
#[test]
fn overlapping_champions_can_separate() {
    // both spawn on (500,500); player 1 MoveTo(v(900,500)); after one step player 1 is on (510,500)
}
#[test]
fn the_lower_id_moves_first() {
    // p1 on (100,500) MoveTo east, p2 on (170,500) MoveTo west, same tick:
    // after one step p1.x == 110 (gap 60, allowed) and p2.x == 170 (step to gap 50, cancelled)
}
#[test]
fn head_on_champions_never_get_closer_than_two_radii() {
    // p1 (100,500)->(700,500) and p2 (700,500)->(100,500) on an open map, 300 ticks:
    // the distance between them is >= 60 after every tick; replaying twice gives equal checksums.
}
#[test]
#[should_panic(expected = "champion radius")]
fn a_zero_radius_is_rejected() {}
#[test]
#[should_panic(expected = "champion radius")]
fn a_radius_above_half_a_cell_is_rejected() {}   // 33
#[test]
fn distance_squared_matches_length() {
    // v(3,4): distance_squared(v(0,0)) == Fixed::from_int(25); v(1,1).distance_squared(v(4,5)) == 25
}
```
Keep `random_commands_never_put_a_champion_in_a_wall` from Task 5 as is: it must still pass.

- [ ] **Step 2: Run to verify they fail:** `cd server && cargo test -p sim-core` — Expected: does not compile, then failures.

- [ ] **Step 3: Implement** the field, its validation, `distance_squared` and the rule. Add `champion_radius: Fixed::from_int(30)` to `test_support::config()` and to the golden scenarios.

- [ ] **Step 4: Check the golden values.** Run `cd server && cargo test -p sim-core --test golden`. Expected: **unchanged** (in the A1 scenario the two champions never come within 60 units of each other). If a value changes, find the tick where they touch before accepting it, and explain it in the commit message.

- [ ] **Step 5: Run** the Done check and `cargo test --workspace --release` — Expected: pass.

- [ ] **Step 6: Commit** `Block champion steps that would overlap another champion`

---

### Task 7: First real map, obstacle golden test, CI and docs

**Files:**
- Create: `content/map/proving-ground.map`, `content/map/README.md`, `server/sim-core/tests/map_file.rs`
- Modify: `server/sim-core/tests/golden.rs`, `.github/workflows/server.yml`, `README.md`, `docs/server-roadmap.md`

**Interfaces:**
- Consumes: public API only (`NavGrid::parse`, `find_path`, `line_of_sight`, `World`, `Replay`)
- Produces: the map file the server will load later, and a second pinned scenario

- [ ] **Step 1: Create `content/map/proving-ground.map`** (24 × 16 cells, 1536 × 1024 units):

```
fucklol-map 1
cell 64
size 24 16
........................
........................
...........#....#####...
...........#....#...#...
...........#....#...#...
...........#....#...#...
...........#....#####...
........................
...........#............
...........#............
....#......#............
.....#.....#............
...........#............
........................
........................
........................
```
Facts the tests rely on: a long wall in column 11 with a one-cell door at row 7; an enclosed pocket (interior cells columns 17 to 19, rows 3 to 5); two wall cells touching diagonally at (4,10) and (5,11).

- [ ] **Step 2: Write `server/sim-core/tests/map_file.rs`** (`const MAP: &str = include_str!("../../../content/map/proving-ground.map");`, helper `center(col,row)` = `(col*64+32, row*64+32)` as `Vec2`)

```rust
#[test] fn parses_with_the_expected_shape()
    // 24 x 16, size() == (1536, 1024); (11,7) walkable; (11,6) and (11,8) blocked; (18,4) walkable (pocket); (16,4) blocked
#[test] fn the_door_row_is_one_straight_leg()
    // find_path(center(2,7), center(21,7)) == vec![center(21,7)]
#[test] fn a_route_that_must_use_the_door_bends()
    // find_path(center(2,1), center(21,12)): len >= 2, last == center(21,12), every consecutive pair has line_of_sight
#[test] fn the_pocket_is_unreachable_and_safe()
    // find_path(center(2,2), center(18,4)): last point's cell is walkable and its Chebyshev distance to cell (18,4) is exactly 3
#[test] fn the_diagonal_gap_between_two_wall_corners_is_closed()
    // !line_of_sight(center(5,10), center(4,11)); find_path(center(5,10), center(4,11)).len() >= 2
```

- [ ] **Step 3: Run:** `cd server && cargo test -p sim-core --test map_file` — Expected: fails until the map file is in place, then passes.

- [ ] **Step 4: Add a second golden scenario** in `tests/golden.rs` on the proving ground: speed 345, radius 30, seed 7, three players:
  - player 1 spawns on `center(2,7)` and gets `MoveTo(center(21,7))` at tick 0;
  - player 2 spawns on `center(21,7)` and gets `MoveTo(center(2,7))` at tick 0, so they meet head-on at the door;
  - player 3 spawns on `center(2,2)`, gets `MoveTo(center(18,4))` (the pocket) at tick 0, then `MoveTo(center(21,12))` at tick 200;
  - one command from unknown player 9, and one `MoveTo` far outside the map from player 3 at tick 400;
  - 900 ticks.
  Add `GOLDEN_OBSTACLES_CHECKSUM` and `GOLDEN_OBSTACLES_TRAIL` (same trail method as the A1 test, every 30 ticks) with tests `golden_obstacles_checksum` and `golden_obstacles_trail`. Run them once, copy the printed values into the constants, run again. The doc comments say "If this value changes, the simulation changed: explain why in the commit message".

- [ ] **Step 5: CI.** In `.github/workflows/server.yml`, add `"content/map/**"` to the `paths` list of both `push` and `pull_request`, so a map change runs the tests.

- [ ] **Step 6: Docs.**
  - `content/map/README.md`: the format from Task 1 (copy it, including the orientation of rows and columns and the half-open cell rule), and one sentence: "The Unity export writes this format; the server reads it, `sim-core` only parses text".
  - `README.md`, `content/` paragraph: replace "The navmesh exported from the Unity scene will go in `content/map/`, because the server computes paths." with "The walkability grid exported from the Unity scene (plain text, format in `content/map/README.md`) goes in `content/map/`, because the server computes paths."
  - `docs/server-roadmap.md`, section A2: replace "Decision first: grid or navmesh…" with the outcome (grid of 64-unit cells, plan link) and add an `Exit:` line: tests pass in debug and release on macOS and Linux, both golden scenarios pinned, the proving-ground map parses and behaves.

- [ ] **Step 7: Run** the Done check and `cargo test --workspace --release` — Expected: pass.

- [ ] **Step 8: Commit** `Add the proving-ground map, obstacle golden test and map CI trigger`

- [ ] **Step 9: Notion.** Record two decisions on the ADR page (French): "Carte en grille de 64 unités plutôt que navmesh" and "Collision par blocage sans poussée (limite connue : deux champions face à face dans un couloir restent bloqués)". Link this plan.

---

## Out of scope

Each is a known limit, not a bug. None blocks A2.

- Head-on champions in a corridor stay stuck (D6). Sliding or pushing comes later if playtests show it matters.
- A champion that arrives next to a stationary champion standing on its target keeps pushing against it forever (its `move_target` is never cleared).
- Leftover movement at a waypoint is lost, so a path with many bends is slightly slower than the speed implies.
- No limit on how often a player may send `MoveTo`: each one can cost up to a full search of 65 536 cells. Measured at the final review (release build, one developer Mac): a search over a whole 256 × 256 map takes about 10 ms, so ten in one tick take about 100 ms, three tick budgets; ten long moves on an open map take about 2 ms. The bound (a `MoveTo` rate limit in the network layer, or a limit inside `sim-core`) is chosen before `game-server` (B3) runs a full-size map.
- No moving obstacles, no per-unit radius against walls, no path cache.
- The map's identity is not part of the replay yet; replay files (B5) must carry a map fingerprint.
