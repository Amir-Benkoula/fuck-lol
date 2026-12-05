//! Match state advanced one tick at a time. Commands are validated here: the server never
//! trusts the client.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Fixed, TICK_RATE, Vec2};

pub type PlayerId = u8;
pub type EntityId = u32;
pub const MAX_MAP_SIZE: i32 = 16_384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSpawn {
    pub player: PlayerId,
    pub position: Vec2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchConfig {
    /// Stored for replays, unused until the first random mechanic.
    pub seed: u64,
    pub map_size: Vec2,
    /// Units per second.
    pub champion_speed: Fixed,
    pub players: Vec<PlayerSpawn>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    MoveTo(Vec2),
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Champion {
    pub id: EntityId,
    pub owner: PlayerId,
    pub position: Vec2,
    pub move_target: Option<Vec2>,
    pub speed_per_tick: Fixed,
}

#[derive(Clone, Debug)]
pub struct World {
    pub(crate) tick: u64,
    pub(crate) map_size: Vec2,
    pub(crate) champions: BTreeMap<EntityId, Champion>,
}

fn clamp_to_map(p: Vec2, map_size: Vec2) -> Vec2 {
    Vec2::new(
        p.x.clamp(Fixed::ZERO, map_size.x),
        p.y.clamp(Fixed::ZERO, map_size.y),
    )
}

impl World {
    pub fn new(config: &MatchConfig) -> World {
        let max = Fixed::from_int(MAX_MAP_SIZE);
        let axis_ok = |a: Fixed| a > Fixed::ZERO && a <= max;
        assert!(
            axis_ok(config.map_size.x) && axis_ok(config.map_size.y),
            "map size must be within 1..={MAX_MAP_SIZE} units"
        );
        assert!(
            config.champion_speed > Fixed::ZERO,
            "champion speed must be positive"
        );
        let speed_per_tick = config.champion_speed / Fixed::from_int(TICK_RATE as i32);

        let mut seen = BTreeSet::new();
        let mut champions = BTreeMap::new();
        for (i, spawn) in config.players.iter().enumerate() {
            assert!(
                seen.insert(spawn.player),
                "duplicate player {}",
                spawn.player
            );
            let id = i as EntityId + 1;
            champions.insert(
                id,
                Champion {
                    id,
                    owner: spawn.player,
                    position: clamp_to_map(spawn.position, config.map_size),
                    move_target: None,
                    speed_per_tick,
                },
            );
        }
        World {
            tick: 0,
            map_size: config.map_size,
            champions,
        }
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn champion_of(&self, player: PlayerId) -> Option<&Champion> {
        self.champions.values().find(|c| c.owner == player)
    }

    pub fn step(&mut self, commands: &[(PlayerId, Command)]) {
        let mut sorted = commands.to_vec();
        sorted.sort_by_key(|(player, _)| *player); // stable: keeps each player's own order
        for (player, command) in sorted {
            let Some(champion) = self.champions.values_mut().find(|c| c.owner == player) else {
                continue;
            };
            champion.move_target = match command {
                Command::MoveTo(t) => Some(clamp_to_map(t, self.map_size)),
                Command::Stop => None,
            };
        }
        for champion in self.champions.values_mut() {
            if let Some(target) = champion.move_target {
                champion.position = champion
                    .position
                    .move_towards(target, champion.speed_per_tick);
                if champion.position == target {
                    champion.move_target = None;
                }
            }
        }
        self.tick += 1;
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub fn v(x: i32, y: i32) -> Vec2 {
        Vec2::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// 1000 x 1000 map, speed 300 (10 units per tick), seed 1,
    /// player 1 spawns at (0, 0), player 2 at (500, 500).
    pub fn config() -> MatchConfig {
        MatchConfig {
            seed: 1,
            map_size: v(1000, 1000),
            champion_speed: Fixed::from_int(300),
            players: vec![
                PlayerSpawn {
                    player: 1,
                    position: v(0, 0),
                },
                PlayerSpawn {
                    player: 2,
                    position: v(500, 500),
                },
            ],
        }
    }
}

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
    fn last_command_wins_in_a_large_interleaved_batch() {
        let mut c = config();
        c.players.push(PlayerSpawn {
            player: 3,
            position: v(100, 100),
        });
        let mut w = World::new(&c);
        let batch: Vec<_> = (0..66)
            .map(|i| (1 + (i % 3) as u8, Command::MoveTo(v(i, 0))))
            .collect();
        w.step(&batch);
        for (player, last_i) in [(1, 63), (2, 64), (3, 65)] {
            assert_eq!(
                w.champion_of(player).unwrap().move_target,
                Some(v(last_i, 0))
            );
        }
    }

    #[test]
    fn hostile_corner_target_on_the_largest_map_does_not_overflow() {
        let mut c = config();
        c.map_size = v(MAX_MAP_SIZE, MAX_MAP_SIZE);
        let mut w = World::new(&c);
        let huge = Fixed::from_raw(i64::MAX);
        w.step(&[(1, Command::MoveTo(Vec2::new(huge, huge)))]);
        for _ in 0..30 {
            w.step(&[]);
        }
        let champion = w.champion_of(1).unwrap();
        assert_eq!(champion.move_target, Some(v(MAX_MAP_SIZE, MAX_MAP_SIZE)));
        let (x, y) = (champion.position.x, champion.position.y);
        let max = Fixed::from_int(MAX_MAP_SIZE);
        assert!(x >= Fixed::ZERO && x <= max && y >= Fixed::ZERO && y <= max);
    }

    #[test]
    #[should_panic(expected = "champion speed")]
    fn zero_speed_is_rejected() {
        let mut c = config();
        c.champion_speed = Fixed::ZERO;
        let _ = World::new(&c);
    }
}
