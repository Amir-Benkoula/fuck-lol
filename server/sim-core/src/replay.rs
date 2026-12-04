use crate::{Command, MatchConfig, PlayerId, World};

/// A command and the tick it was applied on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerCommand {
    pub tick: u64,
    pub player: PlayerId,
    pub command: Command,
}

/// A match config plus the commands applied during the match: re-running it rebuilds the
/// exact same world.
///
/// Commands are stored as received, without validation: validation is part of the simulation,
/// so a replay re-validates them exactly as the match did.
///
/// Replay files (phase B5) will also carry the simulation version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replay {
    pub config: MatchConfig,
    /// Sorted by tick.
    pub commands: Vec<PlayerCommand>,
    /// Number of steps to run.
    pub ticks: u64,
}

impl Replay {
    /// Runs the replay from tick 0 for `ticks` steps. Commands stamped `t` are applied by the
    /// step from tick `t` to `t + 1`; commands stamped `>= ticks` are never applied.
    ///
    /// # Panics
    /// If `commands` is not sorted by tick.
    pub fn run(&self) -> World {
        assert!(
            self.commands.is_sorted_by_key(|c| c.tick),
            "replay commands must be sorted by tick"
        );
        let mut world = World::new(&self.config);
        let mut next = 0;
        let mut batch = Vec::new();
        for tick in 0..self.ticks {
            batch.clear();
            while let Some(c) = self.commands.get(next).filter(|c| c.tick == tick) {
                batch.push((c.player, c.command));
                next += 1;
            }
            world.step(&batch);
        }
        world
    }
}

#[cfg(test)]
mod tests {
    use super::{PlayerCommand, Replay};
    use crate::Command;
    use crate::world::test_support::{config, v};

    #[test]
    fn commands_apply_on_their_tick() {
        let replay = |ticks| Replay {
            config: config(),
            commands: vec![PlayerCommand {
                tick: 5,
                player: 1,
                command: Command::MoveTo(v(100, 0)),
            }],
            ticks,
        };
        assert_eq!(replay(5).run().champion_of(1).unwrap().position, v(0, 0));
        assert_eq!(replay(6).run().champion_of(1).unwrap().position, v(10, 0));
    }

    #[test]
    #[should_panic(expected = "sorted by tick")]
    fn unsorted_commands_are_rejected() {
        let cmd = |tick| PlayerCommand {
            tick,
            player: 1,
            command: Command::Stop,
        };
        let _ = Replay {
            config: config(),
            commands: vec![cmd(3), cmd(1)],
            ticks: 10,
        }
        .run();
    }
}
