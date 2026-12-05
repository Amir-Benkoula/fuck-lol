//! Stable state fingerprint: FNV-1a over an explicit little-endian encoding.
//! Rust's default hasher is not allowed, its output can change between Rust versions.

use crate::world::World;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

impl World {
    /// Fingerprint of the match's dynamic state (tick and champions), equal for equal states on every machine. `map_size` comes from the config and is not hashed.
    pub fn checksum(&self) -> u64 {
        let mut buf = Vec::new();
        buf.extend_from_slice(&self.tick.to_le_bytes());
        let count = u32::try_from(self.champions.len()).expect("champion count fits in u32");
        buf.extend_from_slice(&count.to_le_bytes());
        // BTreeMap iterates in ascending id order.
        for c in self.champions.values() {
            buf.extend_from_slice(&c.id.to_le_bytes());
            buf.push(c.owner);
            buf.extend_from_slice(&c.position.x.raw().to_le_bytes());
            buf.extend_from_slice(&c.position.y.raw().to_le_bytes());
            match c.move_target {
                None => buf.push(0),
                Some(t) => {
                    buf.push(1);
                    buf.extend_from_slice(&t.x.raw().to_le_bytes());
                    buf.extend_from_slice(&t.y.raw().to_le_bytes());
                }
            }
            buf.extend_from_slice(&c.speed_per_tick.raw().to_le_bytes());
        }
        fnv1a64(&buf)
    }
}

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
        assert_eq!(
            World::new(&config()).checksum(),
            World::new(&config()).checksum()
        );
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
        a.step(&[
            (1, Command::MoveTo(v(100, 0))),
            (2, Command::MoveTo(v(0, 0))),
        ]);
        let mut b = World::new(&config());
        b.step(&[
            (2, Command::MoveTo(v(0, 0))),
            (1, Command::MoveTo(v(100, 0))),
        ]);
        assert_eq!(a.checksum(), b.checksum());
    }
}
