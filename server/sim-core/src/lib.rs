//! Deterministic simulation core: same inputs give the same result on every machine.
//!
//! Rules for this crate:
//! - Standard library only, no external dependencies.
//! - No `f32`/`f64` (types and methods; clippy enforces it).
//! - No `HashMap`/`HashSet` (use `BTreeMap`/`BTreeSet`).
//! - No clock, no threads, no I/O, no `unsafe`.
//! - Fixed point is Q32.32 in an `i64`: multiplication rounds toward negative infinity,
//!   division truncates toward zero, overflow and division by zero panic.

mod checksum;
mod fixed;
mod navgrid;
mod pathfind;
mod replay;
mod sightline;
mod vec2;
mod world;

pub use fixed::Fixed;
pub use navgrid::{CELL_SIZE, Cell, MapError, NavGrid};
pub use replay::{PlayerCommand, Replay};
pub use vec2::Vec2;
pub use world::{
    Champion, Command, EntityId, MAX_MAP_SIZE, MatchConfig, PlayerId, PlayerSpawn, World,
};

/// Simulation ticks per second. Speeds are in units per second.
pub const TICK_RATE: u32 = 30;
