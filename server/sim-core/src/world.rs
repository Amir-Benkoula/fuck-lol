//! Match state advanced one tick at a time. Commands are validated here: the server never
//! trusts the client.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Fixed, NavGrid, TICK_RATE, Vec2};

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
    pub nav: NavGrid,
    /// Units per second.
    pub champion_speed: Fixed,
    /// Units. Champions never end a step closer than twice this to another champion.
    pub champion_radius: Fixed,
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
    /// The waypoint being walked to.
    pub move_target: Option<Vec2>,
    /// Waypoints after `move_target`, next first. Non-empty implies `move_target` is `Some`.
    pub path: Vec<Vec2>,
    pub speed_per_tick: Fixed,
}

#[derive(Clone, Debug)]
pub struct World {
    pub(crate) tick: u64,
    pub(crate) nav: NavGrid,
    pub(crate) champion_radius: Fixed,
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
        assert!(
            config.champion_speed > Fixed::ZERO,
            "champion speed must be positive"
        );
        assert!(
            config.champion_radius > Fixed::ZERO && config.champion_radius <= Fixed::from_int(32),
            "champion radius must be in (0, 32]"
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
            let position = clamp_to_map(spawn.position, config.nav.size());
            assert!(
                config.nav.is_walkable(config.nav.cell_of(position)),
                "player {} spawns on a blocked cell",
                spawn.player
            );
            champions.insert(
                id,
                Champion {
                    id,
                    owner: spawn.player,
                    position,
                    move_target: None,
                    path: Vec::new(),
                    speed_per_tick,
                },
            );
        }
        World {
            tick: 0,
            nav: config.nav.clone(),
            champion_radius: config.champion_radius,
            champions,
        }
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn nav(&self) -> &NavGrid {
        &self.nav
    }

    pub fn champion_of(&self, player: PlayerId) -> Option<&Champion> {
        self.champions.values().find(|c| c.owner == player)
    }

    pub fn step(&mut self, commands: &[(PlayerId, Command)]) {
        // The last command of each player in this tick wins: one find_path per champion at most.
        let mut last = BTreeMap::new();
        for &(player, command) in commands {
            last.insert(player, command);
        }
        let map_size = self.nav.size();
        for (player, command) in last {
            let Some(champion) = self.champions.values_mut().find(|c| c.owner == player) else {
                continue;
            };
            match command {
                Command::MoveTo(t) => {
                    let mut leg = self
                        .nav
                        .find_path(champion.position, clamp_to_map(t, map_size));
                    champion.move_target = Some(leg.remove(0));
                    champion.path = leg;
                }
                Command::Stop => {
                    champion.move_target = None;
                    champion.path.clear();
                }
            }
        }
        let min_gap = self.champion_radius * Fixed::from_int(2);
        let min_gap_squared = min_gap * min_gap;
        let ids: Vec<EntityId> = self.champions.keys().copied().collect();
        for id in ids {
            let champion = &self.champions[&id];
            let Some(target) = champion.move_target else {
                continue;
            };
            let next = champion
                .position
                .move_towards(target, champion.speed_per_tick);
            // Rounding can land a step on a wall corner: cancel such a step.
            // The champion then waits where it is until its player sends a new command.
            if !self.nav.is_walkable(self.nav.cell_of(next)) {
                continue;
            }
            // Only a step that closes in on a too-near champion is blocked, so overlapping champions can separate (D6).
            let blocked = self.champions.values().any(|o| {
                let after = next.distance_squared(o.position);
                o.id != id
                    && after < min_gap_squared
                    && after < champion.position.distance_squared(o.position)
            });
            if blocked {
                continue;
            }
            let champion = self.champions.get_mut(&id).expect("id taken from the map");
            champion.position = next;
            if next == target {
                champion.move_target = (!champion.path.is_empty()).then(|| champion.path.remove(0));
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

    /// 16 x 16 open cells (1024 x 1024 units), speed 300 (10 units per tick), seed 1,
    /// player 1 spawns at (0, 0), player 2 at (500, 500).
    pub fn config() -> MatchConfig {
        MatchConfig {
            seed: 1,
            nav: NavGrid::open(16, 16),
            champion_speed: Fixed::from_int(300),
            champion_radius: Fixed::from_int(30),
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
    use crate::Cell;
    use crate::navgrid::test_support::{XorShift, grid, random_grid};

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
        assert_eq!(w.champion_of(1).unwrap().move_target, Some(v(0, 1024)));
    }

    #[test]
    fn extreme_raw_targets_are_clamped_without_panicking() {
        let mut w = World::new(&config());
        let target = Vec2::new(Fixed::from_raw(i64::MIN), Fixed::from_raw(i64::MAX));
        w.step(&[(1, Command::MoveTo(target))]);
        assert_eq!(w.champion_of(1).unwrap().move_target, Some(v(0, 1024)));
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
        c.nav = NavGrid::open(256, 256);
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

    fn walls() -> NavGrid {
        grid(&["....#...", "....#...", "........"])
    }

    fn spawn_at(nav: NavGrid, cell: Cell) -> MatchConfig {
        let position = nav.center_of(cell);
        MatchConfig {
            seed: 1,
            nav,
            champion_speed: Fixed::from_int(300),
            champion_radius: Fixed::from_int(30),
            players: vec![PlayerSpawn {
                player: 1,
                position,
            }],
        }
    }

    #[test]
    fn an_open_field_walks_exactly_like_before() {
        let mut w = World::new(&config());
        let target = v(900, 600);
        w.step(&[(1, Command::MoveTo(target))]);
        let mut before = v(0, 0);
        for _ in 0..200 {
            let now = w.champion_of(1).unwrap().position;
            assert_eq!(now, before.move_towards(target, Fixed::from_int(10)));
            if now == target {
                break;
            }
            before = now;
            w.step(&[]);
        }
        assert_eq!(w.champion_of(1).unwrap().position, target);
    }

    #[test]
    fn a_champion_walks_around_a_wall_and_arrives() {
        let nav = walls();
        let target = nav.center_of(Cell::new(7, 0));
        let mut w = World::new(&spawn_at(nav.clone(), Cell::new(0, 0)));
        w.step(&[(1, Command::MoveTo(target))]);
        for _ in 0..200 {
            let c = w.champion_of(1).unwrap();
            assert!(nav.is_walkable(nav.cell_of(c.position)));
            if c.position == target {
                break;
            }
            w.step(&[]);
        }
        let c = w.champion_of(1).unwrap();
        assert_eq!(c.position, target);
        assert_eq!(c.move_target, None);
        assert!(c.path.is_empty());
    }

    #[test]
    fn an_unreachable_target_stops_at_the_closest_reachable_cell() {
        let nav = grid(&["..#.."]);
        let mut w = World::new(&spawn_at(nav.clone(), Cell::new(0, 0)));
        w.step(&[(1, Command::MoveTo(v(300, 32)))]);
        for _ in 0..60 {
            w.step(&[]);
        }
        let c = w.champion_of(1).unwrap();
        assert_eq!((c.position, c.move_target), (v(96, 32), None));
    }

    #[test]
    fn stop_clears_the_waypoints() {
        let nav = walls();
        let target = nav.center_of(Cell::new(7, 0));
        let mut w = World::new(&spawn_at(nav, Cell::new(0, 0)));
        w.step(&[(1, Command::MoveTo(target))]);
        assert!(!w.champion_of(1).unwrap().path.is_empty());
        w.step(&[(1, Command::Stop)]);
        let c = w.champion_of(1).unwrap();
        assert!(c.move_target.is_none() && c.path.is_empty());
    }

    #[test]
    #[should_panic(expected = "blocked")]
    fn spawning_on_a_blocked_cell_is_rejected() {
        let nav = grid(&["#."]);
        let _ = World::new(&spawn_at(nav, Cell::new(0, 0)));
    }

    #[test]
    fn a_step_into_a_wall_is_cancelled() {
        // Cell (1,0) is a wall; the champion is 10 units from it, so a 10-unit step ends inside it.
        let nav = grid(&[".#"]);
        let mut w = World::new(&spawn_at(nav, Cell::new(0, 0)));
        w.champions.get_mut(&1).unwrap().position = v(54, 32);
        let c = w.champions.get_mut(&1).unwrap();
        c.move_target = Some(v(100, 32));
        c.path = vec![v(110, 32)];
        let before = c.clone();
        w.step(&[]);
        assert_eq!(w.champion_of(1).unwrap(), &before);
    }

    /// Open 16 x 16 map, radius 30; player 1 on `a` (id 1), player 2 on `b` (id 2).
    fn two_at(a: Vec2, b: Vec2) -> World {
        let mut c = config();
        c.players[0].position = a;
        c.players[1].position = b;
        World::new(&c)
    }

    #[test]
    fn champions_cannot_walk_through_each_other() {
        let mut w = two_at(v(100, 500), v(400, 500));
        w.step(&[(1, Command::MoveTo(v(700, 500)))]);
        for _ in 0..99 {
            w.step(&[]);
        }
        let c = w.champion_of(1).unwrap();
        assert_eq!(c.position, v(340, 500));
        assert_eq!(c.move_target, Some(v(700, 500)));
    }

    #[test]
    fn overlapping_champions_can_separate() {
        let mut w = two_at(v(500, 500), v(500, 500));
        w.step(&[(1, Command::MoveTo(v(900, 500)))]);
        assert_eq!(w.champion_of(1).unwrap().position, v(510, 500));
    }

    #[test]
    fn the_lower_id_moves_first() {
        let mut w = two_at(v(100, 500), v(170, 500));
        w.step(&[
            (1, Command::MoveTo(v(700, 500))),
            (2, Command::MoveTo(v(0, 500))),
        ]);
        assert_eq!(w.champion_of(1).unwrap().position, v(110, 500));
        assert_eq!(w.champion_of(2).unwrap().position, v(170, 500));
    }

    #[test]
    fn waypoints_are_walked_in_order_and_reached_exactly() {
        let nav = grid(&["........", "#######.", "........", ".#######", "........"]);
        let (start, target) = (
            nav.center_of(Cell::new(0, 0)),
            nav.center_of(Cell::new(7, 4)),
        );
        let expected = nav.find_path(start, target);
        assert_eq!(expected.len(), 5);
        let mut w = World::new(&spawn_at(nav, Cell::new(0, 0)));
        w.step(&[(1, Command::MoveTo(target))]);
        let mut seen = vec![w.champion_of(1).unwrap().move_target.unwrap()];
        for _ in 0..500 {
            let before = w.champion_of(1).unwrap().move_target;
            if before.is_none() {
                break;
            }
            w.step(&[]);
            let c = w.champion_of(1).unwrap();
            if c.move_target != before {
                assert_eq!(c.position, before.unwrap());
                seen.extend(c.move_target);
            }
        }
        assert_eq!(seen, expected);
        assert_eq!(w.champion_of(1).unwrap().position, target);
    }

    #[test]
    fn head_on_champions_never_get_closer_than_two_radii() {
        let run = || {
            let mut w = two_at(v(100, 500), v(700, 500));
            w.step(&[
                (1, Command::MoveTo(v(700, 500))),
                (2, Command::MoveTo(v(100, 500))),
            ]);
            let mut smallest = Fixed::from_raw(i64::MAX);
            for _ in 0..300 {
                let a = w.champion_of(1).unwrap().position;
                let b = w.champion_of(2).unwrap().position;
                assert!(a.distance_squared(b) >= Fixed::from_int(3600));
                smallest = smallest.min(a.distance_squared(b));
                w.step(&[]);
            }
            let a = w.champion_of(1).unwrap().position;
            let b = w.champion_of(2).unwrap().position;
            assert!(a.distance_squared(b) >= Fixed::from_int(3600));
            smallest = smallest.min(a.distance_squared(b));
            // They really met: both walked, and the closest approach is exactly two radii.
            assert_eq!((a, b), (v(370, 500), v(430, 500)));
            assert_eq!(smallest, Fixed::from_int(3600));
            w.checksum()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn champions_sent_to_the_same_point_stop_before_overlapping() {
        let run = || {
            let mut w = two_at(v(100, 500), v(500, 100));
            let shared = v(500, 500);
            w.step(&[(1, Command::MoveTo(shared)), (2, Command::MoveTo(shared))]);
            for tick in 0..100 {
                if tick > 0 {
                    w.step(&[]);
                }
                let a = w.champion_of(1).unwrap().position;
                let b = w.champion_of(2).unwrap().position;
                assert!(a.distance_squared(b) >= Fixed::from_int(3600));
            }
            // Neither reaches the shared point: D6 blocks, it does not queue.
            let (a, b) = (w.champion_of(1).unwrap(), w.champion_of(2).unwrap());
            assert_eq!((a.position, a.move_target), (v(460, 500), Some(shared)));
            assert_eq!((b.position, b.move_target), (v(500, 450), Some(shared)));
            w.checksum()
        };
        assert_eq!(run(), run());
    }

    #[test]
    #[should_panic(expected = "champion radius")]
    fn a_zero_radius_is_rejected() {
        let mut c = config();
        c.champion_radius = Fixed::ZERO;
        let _ = World::new(&c);
    }

    #[test]
    #[should_panic(expected = "champion radius")]
    fn a_radius_above_half_a_cell_is_rejected() {
        let mut c = config();
        c.champion_radius = Fixed::from_int(33);
        let _ = World::new(&c);
    }

    #[test]
    fn random_commands_never_put_a_champion_in_a_wall() {
        let nav = random_grid(3, 16, 16, 30);
        let walkable: Vec<Cell> = (0..16)
            .flat_map(|row| (0..16).map(move |col| Cell::new(col, row)))
            .filter(|&c| nav.is_walkable(c))
            .collect();
        let players = (0..3)
            .map(|i| PlayerSpawn {
                player: i as u8 + 1,
                position: nav.center_of(walkable[i]),
            })
            .collect();
        let config = MatchConfig {
            seed: 1,
            nav: nav.clone(),
            champion_speed: Fixed::from_int(300),
            champion_radius: Fixed::from_int(30),
            players,
        };
        let run = || {
            let mut rng = XorShift(99);
            let mut w = World::new(&config);
            let (mut saw_min, mut saw_max) = (false, false);
            for _ in 0..2000 {
                let mut commands = Vec::new();
                for player in 1..=3u8 {
                    match rng.next_u64() % 40 {
                        0 | 1 => {
                            let mut axis = || match rng.next_u64() % 8 {
                                0 => {
                                    saw_min = true;
                                    Fixed::from_raw(i64::MIN)
                                }
                                1 => {
                                    saw_max = true;
                                    Fixed::from_raw(i64::MAX)
                                }
                                _ => Fixed::from_raw(rng.next_u64() as i64 >> 20),
                            };
                            let (x, y) = (axis(), axis());
                            commands.push((player, Command::MoveTo(Vec2::new(x, y))));
                        }
                        2 => commands.push((player, Command::Stop)),
                        _ => {}
                    }
                }
                w.step(&commands);
                for c in w.champions.values() {
                    assert!(nav.is_walkable(nav.cell_of(c.position)));
                    // Waypoints walked out of order would leave a target behind a wall.
                    assert!(
                        c.move_target
                            .is_none_or(|t| nav.line_of_sight(c.position, t))
                    );
                }
            }
            assert!(saw_min && saw_max);
            w.checksum()
        };
        assert_eq!(run(), run());
    }
}
