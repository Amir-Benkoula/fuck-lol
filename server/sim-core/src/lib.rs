//! Deterministic simulation core: same inputs give the same result on every machine.
//!
//! Rules for this crate:
//! - Standard library only, no external dependencies.
//! - No `f32`/`f64` arithmetic.
//! - No `HashMap`/`HashSet` (use `BTreeMap`/`BTreeSet`).
//! - No clock, no threads, no I/O, no `unsafe`.
//! - Fixed point is Q32.32 in an `i64`: multiplication rounds toward negative infinity,
//!   division truncates toward zero, overflow and division by zero panic.

mod fixed;
mod vec2;

pub use fixed::Fixed;
pub use vec2::Vec2;

/// Simulation ticks per second. Speeds are in units per second.
pub const TICK_RATE: u32 = 30;
