# sim-core Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Create `sim-core`, a deterministic simulation crate where champions move toward player-commanded targets at 30 Hz, with a state checksum and replays pinned by a golden test in CI.

**Architecture:** A standard-library-only crate in the `server/` Cargo workspace. `World` is a plain value advanced one tick at a time by `World::step`, which validates and applies the tick's commands in a canonical order, then moves the champions. A `Replay` (config, tick-stamped commands, tick count) re-runs a match, and `World::checksum` fingerprints the state with FNV-1a 64 over a fixed byte encoding.

**Tech Stack:** Rust 2024 edition (MSRV 1.85), standard library only, clippy lints as determinism guards, GitHub Actions.

**Spec:** `README.md` (sections "Principles to follow" and "Replays and versions") and `docs/server-roadmap.md` (phase A1).

## Global Constraints

- Workspace `server/Cargo.toml`: resolver `3`, edition `2024`, `rust-version = "1.85"`.
- `[profile.release] overflow-checks = true`: integer overflow panics in every build and never wraps silently.
- `sim-core` depends on the standard library only.
- In `sim-core`: no `f32`/`f64` arithmetic, no `HashMap`/`HashSet`, no clock, no threads, no I/O, no `unsafe`.
- `TICK_RATE = 30` ticks per second. Speeds are in units per second.
- Fixed point is Q32.32 in an `i64`. Multiplication rounds toward negative infinity, division truncates toward zero, overflow and division by zero panic.
- Map coordinates are `0..=map_size` on each axis, with `map_size` at most `MAX_MAP_SIZE = 16_384` units.
- No random mechanic yet: `MatchConfig::seed` is stored for replays, the seeded PRNG arrives with the first random mechanic (M1).
- English for code, comments, test names and commit messages. Work on branch `feature/sim-core-foundation`.

## Review Focus

1. A command from a player who is not in the match: ignored, the world does not change. Test in Task 3.
2. A `MoveTo` target with extreme raw values (`i64::MIN`, `i64::MAX`), as a modified client could send: clamped to the map, no panic. Test in Task 3.
3. Two commands from the same player in one tick: applied in order, the last one wins. Test in Task 3.
4. The same commands arriving in a different order across players: same checksum. Test in Task 4.
5. Debug and release builds: same golden checksum. Run in Task 5, enforced in CI by Task 6.

---

## File Structure

| File | Responsibility |
|---|---|
| `server/Cargo.toml` (modify) | Workspace members, shared package settings, release profile |
| `server/sim-core/Cargo.toml` | Crate manifest and lints |
| `server/sim-core/clippy.toml` | Determinism guards: disallowed types and methods |
| `server/sim-core/src/lib.rs` | Modules, `TICK_RATE`, re-exports |
| `server/sim-core/src/fixed.rs` | `Fixed` |
| `server/sim-core/src/vec2.rs` | `Vec2` |
| `server/sim-core/src/world.rs` | `MatchConfig`, `Command`, `Champion`, `World`, test helpers |
| `server/sim-core/src/checksum.rs` | FNV-1a 64 and `World::checksum` |
| `server/sim-core/src/replay.rs` | `PlayerCommand`, `Replay` |
| `server/sim-core/tests/golden.rs` | Golden replay test |
| `.github/workflows/server.yml` | CI for `server/` |

Unit tests go in a `#[cfg(test)] mod tests` block at the bottom of each source file. Commands below run from `server/` unless stated otherwise.

---

### Task 1: Crate setup and `Fixed`

**Files:**
- Modify: `server/Cargo.toml`
- Create: `server/sim-core/Cargo.toml`, `server/sim-core/clippy.toml`, `server/sim-core/src/lib.rs`, `server/sim-core/src/fixed.rs`

**Interfaces:**
- Consumes: nothing.
- Produces:

```rust
// lib.rs
pub const TICK_RATE: u32 = 30;
pub use fixed::Fixed;

// fixed.rs, derives Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord
pub struct Fixed(i64);
impl Fixed {
    pub const FRAC_BITS: u32 = 32;
    pub const ZERO: Fixed;
    pub const ONE: Fixed;
    pub const fn from_int(n: i32) -> Fixed;
    pub const fn from_raw(raw: i64) -> Fixed;
    pub const fn raw(self) -> i64;
    pub fn from_ratio(num: i64, den: i64) -> Fixed;
    pub fn sqrt(self) -> Fixed;
}
// std::ops::{Add, Sub, Neg, Mul, Div} for Fixed, Output = Fixed
```

- [ ] **Step 1: Create the branch and the crate**

From the repository root: `git switch main && git switch -c feature/sim-core-foundation`

`server/Cargo.toml`:

```toml
[workspace]
resolver = "3"
members = ["sim-core"]

[workspace.package]
edition = "2024"
rust-version = "1.85"

[profile.release]
overflow-checks = true
```

`server/sim-core/Cargo.toml`:

```toml
[package]
name = "sim-core"
version = "0.1.0"
edition.workspace = true
rust-version.workspace = true
publish = false

[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
float_arithmetic = "deny"
```

`server/sim-core/clippy.toml`:

```toml
disallowed-types = [
  { path = "std::collections::HashMap", reason = "iteration order is not deterministic, use BTreeMap" },
  { path = "std::collections::HashSet", reason = "iteration order is not deterministic, use BTreeSet" },
]
disallowed-methods = [
  { path = "std::time::Instant::now", reason = "sim-core must not read the clock" },
  { path = "std::time::SystemTime::now", reason = "sim-core must not read the clock" },
  { path = "std::thread::spawn", reason = "sim-core is single-threaded" },
]
```

`server/sim-core/src/lib.rs`: `mod fixed;`, `pub use fixed::Fixed;`, `pub const TICK_RATE: u32 = 30;`, and a crate doc comment that lists the `sim-core` rules from Global Constraints, one line each. In `fixed.rs`, declare `pub struct Fixed(i64);` with its derives and no methods yet.

- [ ] **Step 2: Write the failing tests** at the bottom of `server/sim-core/src/fixed.rs`

```rust
#[cfg(test)]
mod tests {
    use super::Fixed;

    #[test]
    fn from_int_uses_32_fractional_bits() {
        assert_eq!(Fixed::from_int(5).raw(), 5_i64 << 32);
        assert_eq!(Fixed::ONE, Fixed::from_int(1));
    }

    #[test]
    fn exact_arithmetic() {
        assert_eq!(Fixed::from_int(2) * Fixed::from_int(3), Fixed::from_int(6));
        assert_eq!(Fixed::from_int(7) / Fixed::from_int(2), Fixed::from_ratio(7, 2));
        assert_eq!(Fixed::from_int(-3) * Fixed::from_ratio(1, 2), Fixed::from_ratio(-3, 2));
        assert_eq!(Fixed::from_int(4) - Fixed::from_int(6), -Fixed::from_int(2));
    }

    #[test]
    fn multiplication_rounds_toward_negative_infinity() {
        assert_eq!(Fixed::from_raw(1) * Fixed::from_ratio(1, 2), Fixed::from_raw(0));
        assert_eq!(Fixed::from_raw(-1) * Fixed::from_ratio(1, 2), Fixed::from_raw(-1));
    }

    #[test]
    fn division_truncates_toward_zero() {
        assert_eq!(Fixed::from_raw(3) / Fixed::from_int(2), Fixed::from_raw(1));
        assert_eq!(Fixed::from_raw(-3) / Fixed::from_int(2), Fixed::from_raw(-1));
    }

    #[test]
    fn sqrt_known_values() {
        assert_eq!(Fixed::from_int(9).sqrt(), Fixed::from_int(3));
        assert_eq!(Fixed::from_int(2).sqrt().raw(), 0x1_6A09_E667);
        assert_eq!(Fixed::ZERO.sqrt(), Fixed::ZERO);
    }

    #[test]
    #[should_panic(expected = "fixed-point overflow")]
    fn multiplication_overflow_panics() {
        let _ = Fixed::from_int(i32::MAX) * Fixed::from_int(i32::MAX);
    }

    #[test]
    #[should_panic(expected = "negative")]
    fn sqrt_of_negative_panics() {
        let _ = Fixed::from_int(-1).sqrt();
    }
}
```

- [ ] **Step 3: Run the tests and check they fail**

Run: `cargo test -p sim-core`
Expected: compilation fails with `no function or associated item named 'from_int' found`.

- [ ] **Step 4: Implement `Fixed`** in `server/sim-core/src/fixed.rs` with the interface above

- `Add`, `Sub`, `Neg`: plain `i64` operations on the raw value. Overflow panics through `overflow-checks`.
- `Mul`: `(a as i128 * b as i128) >> 32`, then `i64::try_from(..).expect("fixed-point overflow")`.
- `Div` and `from_ratio`: `((num as i128) << 32) / den as i128`, then the same `try_from(..).expect("fixed-point overflow")`.
- `sqrt`: `assert!(self.0 >= 0, "sqrt of a negative fixed-point number")`, then `((self.0 as u128) << 32).isqrt()` (standard library since Rust 1.84).

- [ ] **Step 5: Run the tests and check they pass**

Run: `cargo test -p sim-core`
Expected: `7 passed`.

- [ ] **Step 6: Check that the determinism guard fires**

Temporarily add `let _ = std::collections::HashMap::<u8, u8>::new();` inside one test, then run `cargo clippy -p sim-core --all-targets -- -D warnings`.
Expected: `error: use of a disallowed type 'std::collections::HashMap'`. Remove the line and run the command again: no warning.

- [ ] **Step 7: Commit**

```bash
git add server/Cargo.toml server/Cargo.lock server/sim-core
git commit -m "Add sim-core crate with Q32.32 fixed-point type"
```

---

### Task 2: `Vec2`

**Files:**
- Create: `server/sim-core/src/vec2.rs`
- Modify: `server/sim-core/src/lib.rs` (`mod vec2;`, `pub use vec2::Vec2;`)

**Interfaces:**
- Consumes: `Fixed` (Task 1).
- Produces:

```rust
// derives Clone, Copy, Debug, PartialEq, Eq
pub struct Vec2 { pub x: Fixed, pub y: Fixed }
impl Vec2 {
    pub const fn new(x: Fixed, y: Fixed) -> Vec2;
    pub fn length(self) -> Fixed;
    pub fn distance(self, other: Vec2) -> Fixed;
    pub fn move_towards(self, target: Vec2, max_step: Fixed) -> Vec2;
}
// std::ops::{Add, Sub} for Vec2, Output = Vec2
```

- [ ] **Step 1: Write the failing tests** at the bottom of `server/sim-core/src/vec2.rs`

```rust
#[cfg(test)]
mod tests {
    use super::Vec2;
    use crate::Fixed;

    fn v(x: i32, y: i32) -> Vec2 {
        Vec2::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    #[test]
    fn length_and_distance() {
        assert_eq!(v(3, 4).length(), Fixed::from_int(5));
        assert_eq!(v(1, 1).distance(v(4, 5)), Fixed::from_int(5));
    }

    #[test]
    fn move_towards_snaps_to_a_target_within_reach() {
        assert_eq!(v(0, 0).move_towards(v(3, 4), Fixed::from_int(5)), v(3, 4));
        assert_eq!(v(0, 0).move_towards(v(3, 4), Fixed::from_int(10)), v(3, 4));
    }

    #[test]
    fn move_towards_axis_aligned_step_is_exact() {
        assert_eq!(v(0, 0).move_towards(v(100, 0), Fixed::from_int(10)), v(10, 0));
    }

    #[test]
    fn move_towards_never_overshoots() {
        let p = v(0, 0).move_towards(v(30, 40), Fixed::from_int(10));
        assert!(p.distance(v(0, 0)) <= Fixed::from_int(10));
        assert!(p.distance(v(30, 40)) >= Fixed::from_int(40));
    }

    #[test]
    fn move_towards_with_zero_step_stays_in_place() {
        assert_eq!(v(1, 1).move_towards(v(5, 5), Fixed::ZERO), v(1, 1));
    }
}
```

- [ ] **Step 2: Run the tests and check they fail**

Run: `cargo test -p sim-core vec2`
Expected: compilation fails, `Vec2` is not defined.

- [ ] **Step 3: Implement `Vec2`** in `server/sim-core/src/vec2.rs`

`length` is `(x * x + y * y).sqrt()`. `move_towards` returns `target` when `self.distance(target) <= max_step`, otherwise it moves each axis by `delta * max_step / distance` (multiply before dividing). The snap rule is what lets a champion land exactly on its target despite rounding. Doc comment on `length`: coordinates within `MAX_MAP_SIZE` keep `x² + y²` at most 2²⁹, against the Q32.32 limit of 2³¹.

> Execution note (2026-12-04): the first version of this step said `self + (target - self).scale(max_step / distance)`. It failed `move_towards_axis_aligned_step_is_exact` because 10/100 is inexact in Q32.32, so the implementation multiplies before dividing and `scale` was removed as unused.

- [ ] **Step 4: Run the tests and check they pass**

Run: `cargo test -p sim-core`
Expected: `12 passed`.

- [ ] **Step 5: Commit**

```bash
git add server/sim-core
git commit -m "Add Vec2 with deterministic move_towards"
```

---

### Task 3: `World`, commands and movement

**Files:**
- Create: `server/sim-core/src/world.rs`
- Modify: `server/sim-core/src/lib.rs` (`mod world;`, `pub use world::{Champion, Command, EntityId, MatchConfig, MAX_MAP_SIZE, PlayerId, PlayerSpawn, World};`)

**Interfaces:**
- Consumes: `Fixed`, `Vec2`, `TICK_RATE`.
- Produces:

```rust
pub type PlayerId = u8;
pub type EntityId = u32;
pub const MAX_MAP_SIZE: i32 = 16_384;

// derives Clone, Debug, PartialEq, Eq
pub struct PlayerSpawn { pub player: PlayerId, pub position: Vec2 }

// derives Clone, Debug, PartialEq, Eq
pub struct MatchConfig {
    pub seed: u64,             // stored for replays, unused until the first random mechanic
    pub map_size: Vec2,
    pub champion_speed: Fixed, // units per second
    pub players: Vec<PlayerSpawn>,
}

// derives Clone, Copy, Debug, PartialEq, Eq
pub enum Command { MoveTo(Vec2), Stop }

// derives Clone, Debug, PartialEq, Eq
pub struct Champion {
    pub id: EntityId,
    pub owner: PlayerId,
    pub position: Vec2,
    pub move_target: Option<Vec2>,
    pub speed_per_tick: Fixed,
}

// derives Clone, Debug
pub struct World {
    pub(crate) tick: u64,
    pub(crate) map_size: Vec2,
    pub(crate) champions: BTreeMap<EntityId, Champion>,
}
impl World {
    pub fn new(config: &MatchConfig) -> World;
    pub fn tick(&self) -> u64;
    pub fn champion_of(&self, player: PlayerId) -> Option<&Champion>;
    pub fn step(&mut self, commands: &[(PlayerId, Command)]);
}

#[cfg(test)]
pub(crate) mod test_support {
    pub fn v(x: i32, y: i32) -> Vec2;
    /// 1000 x 1000 map, speed 300 (10 units per tick), seed 1,
    /// player 1 spawns at (0, 0), player 2 at (500, 500).
    pub fn config() -> MatchConfig;
}
```

`World::new` rules:
- Panics with `map size must be within 1..=16384 units` if an axis of `map_size` is `<= 0` or `> MAX_MAP_SIZE`.
- Panics with `duplicate player {id}` if a player appears twice in `players`.
- Panics with `champion speed must be positive` if `champion_speed <= 0`.
- Champion ids are `1, 2, …` in `players` order. Spawn positions are clamped to the map. `speed_per_tick = champion_speed / Fixed::from_int(TICK_RATE as i32)`.

`World::step` rules, in this order:
1. Stable-sort a copy of `commands` by player id, which keeps each player's own order.
2. For each command, find the champion owned by the player and ignore the command if there is none. `MoveTo(t)` sets `move_target` to `t` clamped to `0..=map_size` on each axis. `Stop` sets it to `None`.
3. For each champion in ascending id with a target: `position = position.move_towards(target, speed_per_tick)`, and clear the target once `position == target`.
4. `tick += 1`.

- [ ] **Step 1: Write the failing tests** at the bottom of `server/sim-core/src/world.rs`

```rust
#[cfg(test)]
mod tests {
    use super::test_support::{config, v};
    use super::*;

    #[test]
    fn new_world_spawns_one_champion_per_player() {
        let w = World::new(&config());
        assert_eq!(w.tick(), 0);
        assert_eq!(w.champion_of(1).unwrap().position, v(0, 0));
        assert_eq!(w.champion_of(2).unwrap().position, v(500, 500));
        assert!(w.champion_of(3).is_none());
    }

    #[test]
    fn move_to_walks_10_units_per_tick_at_speed_300() {
        let mut w = World::new(&config());
        w.step(&[(1, Command::MoveTo(v(100, 0)))]);
        assert_eq!(w.champion_of(1).unwrap().position, v(10, 0));
        for _ in 0..8 {
            w.step(&[]);
        }
        assert_eq!(w.champion_of(1).unwrap().position, v(90, 0));
        w.step(&[]);
        let c = w.champion_of(1).unwrap();
        assert_eq!((c.position, c.move_target), (v(100, 0), None));
        assert_eq!(w.tick(), 10);
    }

    #[test]
    fn stop_clears_the_target() {
        let mut w = World::new(&config());
        w.step(&[(1, Command::MoveTo(v(100, 0)))]);
        w.step(&[(1, Command::Stop)]);
        let c = w.champion_of(1).unwrap();
        assert_eq!((c.position, c.move_target), (v(10, 0), None));
    }

    #[test]
    fn targets_are_clamped_to_the_map() {
        let mut w = World::new(&config());
        w.step(&[(1, Command::MoveTo(v(-50, 20_000)))]);
        assert_eq!(w.champion_of(1).unwrap().move_target, Some(v(0, 1000)));
    }

    #[test]
    fn extreme_raw_targets_are_clamped_without_panicking() {
        let mut w = World::new(&config());
        let target = Vec2::new(Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
        w.step(&[(1, Command::MoveTo(target))]);
        assert_eq!(w.champion_of(1).unwrap().move_target, Some(v(0, 1000)));
    }

    #[test]
    fn commands_from_unknown_players_are_ignored() {
        let mut with = World::new(&config());
        let mut without = World::new(&config());
        with.step(&[(9, Command::MoveTo(v(100, 100)))]);
        without.step(&[]);
        assert_eq!(with.champion_of(1), without.champion_of(1));
        assert_eq!(with.champion_of(2), without.champion_of(2));
    }

    #[test]
    fn last_command_of_a_player_in_a_tick_wins() {
        let mut a = World::new(&config());
        a.step(&[(1, Command::MoveTo(v(100, 0))), (1, Command::Stop)]);
        assert_eq!(a.champion_of(1).unwrap().move_target, None);

        let mut b = World::new(&config());
        b.step(&[(1, Command::Stop), (1, Command::MoveTo(v(100, 0)))]);
        assert_eq!(b.champion_of(1).unwrap().move_target, Some(v(100, 0)));
    }

    #[test]
    #[should_panic(expected = "duplicate player")]
    fn duplicate_players_are_rejected() {
        let mut c = config();
        c.players.push(c.players[0].clone());
        let _ = World::new(&c);
    }

    #[test]
    #[should_panic(expected = "map size")]
    fn oversized_maps_are_rejected() {
        let mut c = config();
        c.map_size = v(MAX_MAP_SIZE + 1, 1000);
        let _ = World::new(&c);
    }

    #[test]
    #[should_panic(expected = "champion speed")]
    fn zero_speed_is_rejected() {
        let mut c = config();
        c.champion_speed = Fixed::ZERO;
        let _ = World::new(&c);
    }
}
```

- [ ] **Step 2: Run the tests and check they fail**

Run: `cargo test -p sim-core world`
Expected: compilation fails, `World` is not defined.

- [ ] **Step 3: Implement `world.rs`** with the interface and rules above, including `test_support`

- [ ] **Step 4: Run the tests and check they pass**

Run: `cargo test -p sim-core`
Expected: `22 passed`.

- [ ] **Step 5: Commit**

```bash
git add server/sim-core
git commit -m "Add World with validated move commands"
```

---

### Task 4: State checksum

**Files:**
- Create: `server/sim-core/src/checksum.rs`
- Modify: `server/sim-core/src/lib.rs` (`mod checksum;`)

**Interfaces:**
- Consumes: the `pub(crate)` fields of `World` and `test_support` (Task 3).
- Produces:

```rust
pub(crate) fn fnv1a64(bytes: &[u8]) -> u64;
impl World { pub fn checksum(&self) -> u64; }
```

`fnv1a64`: start from `0xcbf2_9ce4_8422_2325`, then for each byte `hash ^= u64::from(byte); hash = hash.wrapping_mul(0x0000_0100_0000_01b3)`.

`checksum` hashes this encoding, all integers little-endian, in this order:
1. `tick` as `u64`
2. the number of champions as `u32`
3. for each champion in ascending id: `id` (`u32`), `owner` (`u8`), `position.x.raw()` and `position.y.raw()` (`i64`), `move_target` as `0u8` for `None` or `1u8` followed by `x.raw()` and `y.raw()` (`i64`), then `speed_per_tick.raw()` (`i64`)

- [ ] **Step 1: Write the failing tests** at the bottom of `server/sim-core/src/checksum.rs`

```rust
#[cfg(test)]
mod tests {
    use super::fnv1a64;
    use crate::world::test_support::{config, v};
    use crate::{Command, World};

    #[test]
    fn fnv1a64_matches_reference_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn identical_worlds_have_identical_checksums() {
        assert_eq!(World::new(&config()).checksum(), World::new(&config()).checksum());
    }

    #[test]
    fn checksum_changes_when_a_champion_moves() {
        let mut w = World::new(&config());
        let before = w.checksum();
        w.step(&[(1, Command::MoveTo(v(100, 0)))]);
        assert_ne!(w.checksum(), before);
    }

    #[test]
    fn checksum_ignores_arrival_order_across_players() {
        let mut a = World::new(&config());
        a.step(&[(1, Command::MoveTo(v(100, 0))), (2, Command::MoveTo(v(0, 0)))]);
        let mut b = World::new(&config());
        b.step(&[(2, Command::MoveTo(v(0, 0))), (1, Command::MoveTo(v(100, 0)))]);
        assert_eq!(a.checksum(), b.checksum());
    }
}
```

- [ ] **Step 2: Run the tests and check they fail**

Run: `cargo test -p sim-core checksum`
Expected: compilation fails, `fnv1a64` and `checksum` are not defined.

- [ ] **Step 3: Implement `checksum.rs`**: build the encoding above into a `Vec<u8>` and return `fnv1a64` of it

- [ ] **Step 4: Run the tests and check they pass**

Run: `cargo test -p sim-core`
Expected: `26 passed`.

- [ ] **Step 5: Commit**

```bash
git add server/sim-core
git commit -m "Add FNV-1a state checksum to World"
```

---

### Task 5: Replays and the golden test

**Files:**
- Create: `server/sim-core/src/replay.rs`, `server/sim-core/tests/golden.rs`
- Modify: `server/sim-core/src/lib.rs` (`mod replay;`, `pub use replay::{PlayerCommand, Replay};`)

**Interfaces:**
- Consumes: `World::new`, `World::step`, `World::checksum`, `World::tick`, `MatchConfig`, `Command`, `PlayerId`, `test_support`.
- Produces:

```rust
// derives Clone, Copy, Debug, PartialEq, Eq
pub struct PlayerCommand { pub tick: u64, pub player: PlayerId, pub command: Command }

// derives Clone, Debug, PartialEq, Eq
pub struct Replay {
    pub config: MatchConfig,
    pub commands: Vec<PlayerCommand>, // sorted by tick, stored as received
    pub ticks: u64,
}
impl Replay {
    pub fn run(&self) -> World;
}
```

`run` starts from `World::new(&self.config)` and calls `step` `ticks` times. Commands stamped `t` are applied by the step that goes from tick `t` to `t + 1`, and commands stamped `>= ticks` are never applied. `run` panics with `replay commands must be sorted by tick` when `commands` is not sorted (`is_sorted_by_key`). Commands are stored unvalidated because validation is part of the simulation, so a replay re-validates them exactly as the match did. Doc comment: replay files (phase B5) will also carry the simulation version.

- [ ] **Step 1: Write the failing tests** at the bottom of `server/sim-core/src/replay.rs`

```rust
#[cfg(test)]
mod tests {
    use super::{PlayerCommand, Replay};
    use crate::world::test_support::{config, v};
    use crate::Command;

    #[test]
    fn commands_apply_on_their_tick() {
        let replay = |ticks| Replay {
            config: config(),
            commands: vec![PlayerCommand { tick: 5, player: 1, command: Command::MoveTo(v(100, 0)) }],
            ticks,
        };
        assert_eq!(replay(5).run().champion_of(1).unwrap().position, v(0, 0));
        assert_eq!(replay(6).run().champion_of(1).unwrap().position, v(10, 0));
    }

    #[test]
    #[should_panic(expected = "sorted by tick")]
    fn unsorted_commands_are_rejected() {
        let cmd = |tick| PlayerCommand { tick, player: 1, command: Command::Stop };
        let _ = Replay { config: config(), commands: vec![cmd(3), cmd(1)], ticks: 10 }.run();
    }
}
```

- [ ] **Step 2: Run the tests and check they fail**

Run: `cargo test -p sim-core replay`
Expected: compilation fails, `Replay` is not defined.

- [ ] **Step 3: Implement `Replay::run`** in `server/sim-core/src/replay.rs`

Walk `commands` with a cursor (one pass, no per-tick filtering of the whole list) and pass each tick's `(player, command)` pairs to `step`.

- [ ] **Step 4: Run the tests and check they pass**

Run: `cargo test -p sim-core`
Expected: `28 passed`.

- [ ] **Step 5: Write the golden test** in `server/sim-core/tests/golden.rs`

```rust
use sim_core::{Command, Fixed, MatchConfig, PlayerCommand, PlayerSpawn, Replay, Vec2};

/// Checksum of `scenario()` after 900 ticks (30 seconds).
/// If this value changes, the simulation changed: explain why in the commit message.
const GOLDEN_CHECKSUM: u64 = 0;

fn v(x: i32, y: i32) -> Vec2 {
    Vec2::new(Fixed::from_int(x), Fixed::from_int(y))
}

fn cmd(tick: u64, player: u8, command: Command) -> PlayerCommand {
    PlayerCommand { tick, player, command }
}

fn scenario() -> Replay {
    Replay {
        config: MatchConfig {
            seed: 42,
            map_size: v(14_000, 14_000),
            champion_speed: Fixed::from_int(345),
            players: vec![
                PlayerSpawn { player: 1, position: v(500, 500) },
                PlayerSpawn { player: 2, position: v(13_500, 13_500) },
            ],
        },
        commands: vec![
            cmd(0, 1, Command::MoveTo(v(7_000, 7_000))),
            cmd(0, 2, Command::MoveTo(v(7_000, 7_000))),
            cmd(45, 1, Command::MoveTo(v(3_000, 9_000))),
            cmd(90, 2, Command::MoveTo(v(20_000, -500))), // outside the map: clamped
            cmd(91, 9, Command::MoveTo(v(1, 1))),         // unknown player: ignored
            cmd(120, 1, Command::Stop),
            cmd(120, 1, Command::MoveTo(v(6_000, 1_000))), // same tick: the last command wins
            cmd(400, 2, Command::Stop),
        ],
        ticks: 900,
    }
}

#[test]
fn golden_replay_checksum() {
    let world = scenario().run();
    assert_eq!(world.tick(), 900);
    assert_eq!(world.checksum(), GOLDEN_CHECKSUM);
}
```

- [ ] **Step 6: Pin the golden checksum**

Run: `cargo test -p sim-core --test golden`
Expected: FAIL with `left: <N>` and `right: 0`. Set `GOLDEN_CHECKSUM` to `<N>`, then run `cargo test -p sim-core --test golden` and `cargo test -p sim-core --release --test golden`.
Expected: both pass with the same constant.

- [ ] **Step 7: Run clippy**

Run: `cargo clippy -p sim-core --all-targets -- -D warnings`
Expected: no warning.

- [ ] **Step 8: Commit**

```bash
git add server/sim-core
git commit -m "Add replays and golden replay test"
```

---

### Task 6: CI and README

**Files:**
- Create: `.github/workflows/server.yml`
- Modify: `README.md`

**Interfaces:**
- Consumes: the whole `sim-core` crate.
- Produces: a `server` workflow that formats, lints and tests the workspace in debug and release.

- [ ] **Step 1: Create `.github/workflows/server.yml`**

```yaml
name: server

on:
  push:
    branches: [main]
    paths: ["server/**", ".github/workflows/server.yml"]
  pull_request:
    paths: ["server/**", ".github/workflows/server.yml"]

jobs:
  test:
    runs-on: ubuntu-latest
    defaults:
      run:
        working-directory: server
    steps:
      - uses: actions/checkout@v5
      - uses: dtolnay/rust-toolchain@stable
        with:
          components: clippy, rustfmt
      - uses: Swatinem/rust-cache@v2
        with:
          workspaces: server
      - run: cargo fmt --all --check
      - run: cargo clippy --workspace --all-targets -- -D warnings
      - run: cargo test --workspace
      - run: cargo test --workspace --release
```

Do not mark this workflow as a required status check while it uses path filters: pull requests that do not touch `server/` would wait for it forever.

- [ ] **Step 2: Update `README.md`**

- "Status": replace "There is no game code yet." with "The server has its first crate, `sim-core`: deterministic movement, state checksum and replays." In the table, replace "Empty Cargo workspace in `server/`" with "`sim-core` crate in `server/`" and "Docker and CI" with "Docker".
- "`server/`": replace "Cargo workspace, currently without members. Planned crates:" with "Cargo workspace. `sim-core` exists, the other crates are planned:".
- "Getting started": replace the `cargo build` block and the sentence after it with a `cargo test` block, followed by "`cargo test --release` must pass with the same golden checksum."
- "Documentation": add "Server roadmap: `docs/server-roadmap.md`." before the Notion list.

- [ ] **Step 3: Run the CI commands locally**

Run, in order: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo test --workspace --release`
Expected: no formatting diff, no warning, and in both test runs `28 passed` for the unit tests and `1 passed` for `golden`.

- [ ] **Step 4: Commit**

```bash
git add .github/workflows/server.yml README.md
git commit -m "Add server CI workflow and update README"
```

- [ ] **Step 5: Check CI on Linux** (pushing needs the team's go-ahead)

Push `feature/sim-core-foundation`, open a pull request, and check that the `server` workflow passes. A green run proves the golden checksum is identical on Linux x86_64 and on the developers' macOS machines.
