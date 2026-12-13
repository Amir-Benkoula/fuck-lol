use sim_core::{Command, Fixed, MatchConfig, NavGrid, PlayerCommand, PlayerSpawn, Replay, Vec2};

/// Checksum of `scenario()` after 900 ticks (30 seconds).
/// If this value changes, the simulation changed: explain why in the commit message.
const GOLDEN_CHECKSUM: u64 = 10594735437555255734;

fn v(x: i32, y: i32) -> Vec2 {
    Vec2::new(Fixed::from_int(x), Fixed::from_int(y))
}

fn cmd(tick: u64, player: u8, command: Command) -> PlayerCommand {
    PlayerCommand {
        tick,
        player,
        command,
    }
}

fn scenario() -> Replay {
    Replay {
        config: MatchConfig {
            seed: 42,
            nav: NavGrid::open(219, 219),
            champion_speed: Fixed::from_int(345),
            champion_radius: Fixed::from_int(30),
            players: vec![
                PlayerSpawn {
                    player: 1,
                    position: v(500, 500),
                },
                PlayerSpawn {
                    player: 2,
                    position: v(13_500, 13_500),
                },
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

/// Fold of the checksums of `scenario()` after every 30 ticks (each second), from tick 30 to 900.
/// It catches simulation changes that a later snap-to-target erases from the final state.
/// If this value changes, the simulation changed: explain why in the commit message.
const GOLDEN_TRAIL: u64 = 12588907234081821224;

#[test]
fn golden_replay_checksum_trail() {
    let trail = (1..=30).fold(0xcbf2_9ce4_8422_2325_u64, |h, k| {
        let world = Replay {
            ticks: 30 * k,
            ..scenario()
        }
        .run();
        (h ^ world.checksum()).wrapping_mul(0x0000_0100_0000_01b3)
    });
    assert_eq!(trail, GOLDEN_TRAIL);
}
