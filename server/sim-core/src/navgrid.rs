//! Navigation grid: square cells of `CELL_SIZE` units, each walkable or blocked.
//!
//! Map text format (version 1):
//! ```text
//! fucklol-map 1
//! cell 64
//! size <width> <height>
//! <height rows of exactly <width> characters: '.' walkable, '#' blocked>
//! ```

use std::fmt;

use crate::fixed::Fixed;
use crate::vec2::Vec2;
use crate::world::MAX_MAP_SIZE;

pub const CELL_SIZE: i32 = 64;
pub const MAX_CELLS_PER_AXIS: u32 = 256;
const _: () = assert!(MAX_CELLS_PER_AXIS as i32 * CELL_SIZE == MAX_MAP_SIZE);

/// Raw fixed-point length of one cell.
pub(crate) const CELL_RAW: i64 = (CELL_SIZE as i64) << Fixed::FRAC_BITS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cell {
    pub col: u32,
    pub row: u32,
}

impl Cell {
    pub const fn new(col: u32, row: u32) -> Cell {
        Cell { col, row }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavGrid {
    width: u32,
    height: u32,
    /// Row-major, `true` = blocked.
    blocked: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapError {
    /// Header line `line` (1-based) is missing or not what the format requires.
    BadHeader { line: usize },
    /// Width or height is not a number from 1 to 256.
    BadSize,
    /// Row `line` (1-based) does not have exactly `width` characters.
    BadRowLength { line: usize },
    /// Row `line` contains a character other than '.' or '#'.
    UnknownCharacter { line: usize },
    /// Fewer rows than `height`.
    MissingRows,
    /// Lines after the last row.
    ExtraLines { line: usize },
    /// Every cell is blocked.
    NothingWalkable,
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapError::BadHeader { line } => write!(f, "line {line}: bad or missing header"),
            MapError::BadSize => write!(f, "width and height must be 1 to {MAX_CELLS_PER_AXIS}"),
            MapError::BadRowLength { line } => write!(f, "line {line}: wrong row length"),
            MapError::UnknownCharacter { line } => {
                write!(f, "line {line}: row characters must be '.' or '#'")
            }
            MapError::MissingRows => write!(f, "fewer rows than the declared height"),
            MapError::ExtraLines { line } => write!(f, "line {line}: unexpected extra line"),
            MapError::NothingWalkable => write!(f, "the map has no walkable cell"),
        }
    }
}

impl std::error::Error for MapError {}

fn check_axis(n: u32) -> bool {
    (1..=MAX_CELLS_PER_AXIS).contains(&n)
}

impl NavGrid {
    /// All cells walkable. Panics unless both sizes are 1 to 256 cells.
    pub fn open(width: u32, height: u32) -> NavGrid {
        assert!(
            check_axis(width) && check_axis(height),
            "grid must have 1 to {MAX_CELLS_PER_AXIS} cells per axis"
        );
        NavGrid {
            width,
            height,
            blocked: vec![false; (width * height) as usize],
        }
    }

    pub fn parse(text: &str) -> Result<NavGrid, MapError> {
        let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let mut header = |n: usize, expected: &str| {
            let line = lines.next().ok_or(MapError::BadHeader { line: n })?;
            line.strip_prefix(expected)
                .ok_or(MapError::BadHeader { line: n })
        };
        if header(1, "fucklol-map ")? != "1" {
            return Err(MapError::BadHeader { line: 1 });
        }
        if header(2, "cell ")? != "64" {
            return Err(MapError::BadHeader { line: 2 });
        }
        let size = header(3, "size ")?;
        let (w, h) = size.split_once(' ').ok_or(MapError::BadSize)?;
        // `u32::from_str` accepts a leading '+', the format does not.
        let num = |s: &str| {
            if s.starts_with('+') {
                return Err(MapError::BadSize);
            }
            s.parse::<u32>().map_err(|_| MapError::BadSize)
        };
        let (width, height) = (num(w)?, num(h)?);
        if !check_axis(width) || !check_axis(height) {
            return Err(MapError::BadSize);
        }

        let mut blocked = Vec::with_capacity((width * height) as usize);
        for row in 0..height as usize {
            let line_no = row + 4;
            let line = lines.next().ok_or(MapError::MissingRows)?;
            if line.len() != width as usize {
                return Err(MapError::BadRowLength { line: line_no });
            }
            for b in line.bytes() {
                match b {
                    b'.' => blocked.push(false),
                    b'#' => blocked.push(true),
                    _ => return Err(MapError::UnknownCharacter { line: line_no }),
                }
            }
        }
        // One empty piece after the last row is just the trailing newline.
        if lines.next().is_some_and(|l| !l.is_empty()) || lines.next().is_some() {
            return Err(MapError::ExtraLines {
                line: height as usize + 4,
            });
        }
        if blocked.iter().all(|&b| b) {
            return Err(MapError::NothingWalkable);
        }
        Ok(NavGrid {
            width,
            height,
            blocked,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Grid size in units.
    pub fn size(&self) -> Vec2 {
        Vec2::new(
            Fixed::from_raw(self.width as i64 * CELL_RAW),
            Fixed::from_raw(self.height as i64 * CELL_RAW),
        )
    }

    /// False for cells outside the grid.
    pub fn is_walkable(&self, cell: Cell) -> bool {
        cell.col < self.width
            && cell.row < self.height
            && !self.blocked[(cell.row * self.width + cell.col) as usize]
    }

    /// Cells are half-open; points outside the grid clamp to the nearest cell,
    /// and the far edge belongs to the last cell.
    pub fn cell_of(&self, p: Vec2) -> Cell {
        let axis = |raw: i64, cells: u32| {
            let clamped = raw.clamp(0, cells as i64 * CELL_RAW);
            ((clamped / CELL_RAW) as u32).min(cells - 1)
        };
        Cell::new(axis(p.x.raw(), self.width), axis(p.y.raw(), self.height))
    }

    /// Centre of a cell. Panics if the cell is outside the grid.
    pub fn center_of(&self, cell: Cell) -> Vec2 {
        assert!(
            cell.col < self.width && cell.row < self.height,
            "cell outside the grid"
        );
        let axis = |i: u32| Fixed::from_raw(i as i64 * CELL_RAW + CELL_RAW / 2);
        Vec2::new(axis(cell.col), axis(cell.row))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Rows of '.' (walkable) and '#' (blocked). Panics on bad input.
    pub fn grid(rows: &[&str]) -> NavGrid {
        let text = format!(
            "fucklol-map 1\ncell 64\nsize {} {}\n{}\n",
            rows[0].len(),
            rows.len(),
            rows.join("\n")
        );
        NavGrid::parse(&text).expect("test grid")
    }

    /// Standard xorshift64 (shifts 13, 7, 17).
    pub struct XorShift(pub u64);

    impl XorShift {
        pub fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
    }

    /// One draw per cell in row-major order; cell (0,0) is always walkable.
    pub fn random_grid(seed: u64, width: u32, height: u32, blocked_percent: u32) -> NavGrid {
        let mut g = NavGrid::open(width, height);
        let mut rng = XorShift(seed);
        for b in g.blocked.iter_mut() {
            *b = rng.next_u64() % 100 < blocked_percent as u64;
        }
        g.blocked[0] = false;
        g
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{XorShift, grid, random_grid};
    use super::*;
    use crate::world::test_support::v;

    #[test]
    fn parses_a_small_map() {
        let g = NavGrid::parse("fucklol-map 1\ncell 64\nsize 3 2\n.#.\n...\n").unwrap();
        assert_eq!((g.width(), g.height()), (3, 2));
        assert_eq!(g.size(), v(192, 128));
        assert!(g.is_walkable(Cell::new(0, 0)) && !g.is_walkable(Cell::new(1, 0)));
        assert!(g.is_walkable(Cell::new(1, 1)));
    }

    #[test]
    fn test_helpers_build_grids() {
        let g = grid(&[".#", ".."]);
        assert!(!g.is_walkable(Cell::new(1, 0)) && g.is_walkable(Cell::new(1, 1)));
        let r = random_grid(7, 10, 10, 100);
        assert!(r.is_walkable(Cell::new(0, 0)) && !r.is_walkable(Cell::new(1, 0)));
        assert_eq!(r, random_grid(7, 10, 10, 100));
    }

    #[test]
    fn crlf_and_missing_final_newline_are_accepted() {
        assert!(NavGrid::parse("fucklol-map 1\r\ncell 64\r\nsize 2 1\r\n..").is_ok());
    }

    #[test]
    fn cells_outside_the_grid_are_not_walkable() {
        let g = NavGrid::open(2, 2);
        for cell in [
            Cell::new(2, 0),
            Cell::new(0, 2),
            Cell::new(u32::MAX, u32::MAX),
        ] {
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
            format!("{H}size +1 1\n.\n"),     // a leading plus
            format!("{H}size 2 2\n..\n"),     // missing row
            format!("{H}size 2 1\n.\n"),      // short row
            format!("{H}size 2 1\n...\n"),    // long row
            format!("{H}size 2 1\n.x\n"),     // unknown character
            format!("{H}size 2 1\n..\n..\n"), // extra row
            format!("{H}size 2 1\n..\ntrailing\n"),
            format!("{H}size 1 1\n#\n"), // nothing walkable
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
            let bytes: Vec<u8> = (0..rng.next_u64() % 64)
                .map(|_| rng.next_u64() as u8)
                .collect();
            let _ = NavGrid::parse(&String::from_utf8_lossy(&bytes));
        }
    }
}
