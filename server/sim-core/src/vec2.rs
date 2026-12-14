use std::ops::{Add, Sub};

use crate::Fixed;

/// A 2D vector of fixed-point coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vec2 {
    pub x: Fixed,
    pub y: Fixed,
}

impl Vec2 {
    pub const fn new(x: Fixed, y: Fixed) -> Vec2 {
        Vec2 { x, y }
    }

    /// Coordinates within `MAX_MAP_SIZE` (16 384) keep `x² + y²` at most 2²⁹, against the Q32.32 limit of 2³¹: raising `MAX_MAP_SIZE` above 32 767 would overflow here.
    pub fn length_squared(self) -> Fixed {
        self.x * self.x + self.y * self.y
    }

    pub fn length(self) -> Fixed {
        self.length_squared().sqrt()
    }

    /// Inputs must be map points (see `length_squared`): points far outside the map overflow and panic, so callers clamp client points first.
    pub fn distance_squared(self, other: Vec2) -> Fixed {
        (other - self).length_squared()
    }

    pub fn distance(self, other: Vec2) -> Fixed {
        (other - self).length()
    }

    /// Moves at most `max_step` towards `target`. Snaps onto `target` when it is within
    /// reach, so rounding can never leave a champion next to its destination.
    pub fn move_towards(self, target: Vec2, max_step: Fixed) -> Vec2 {
        let distance = self.distance(target);
        if distance <= max_step {
            return target;
        }
        // Multiply before dividing: `scale(max_step / distance)` would round the ratio
        // (e.g. 10/100) and make axis-aligned steps inexact.
        let delta = target - self;
        self + Vec2::new(delta.x * max_step / distance, delta.y * max_step / distance)
    }
}

impl Add for Vec2 {
    type Output = Vec2;

    fn add(self, rhs: Vec2) -> Vec2 {
        Vec2::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for Vec2 {
    type Output = Vec2;

    fn sub(self, rhs: Vec2) -> Vec2 {
        Vec2::new(self.x - rhs.x, self.y - rhs.y)
    }
}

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
    fn distance_squared_matches_length() {
        assert_eq!(v(3, 4).distance_squared(v(0, 0)), Fixed::from_int(25));
        assert_eq!(v(1, 1).distance_squared(v(4, 5)), Fixed::from_int(25));
    }

    #[test]
    fn move_towards_snaps_to_a_target_within_reach() {
        assert_eq!(v(0, 0).move_towards(v(3, 4), Fixed::from_int(5)), v(3, 4));
        assert_eq!(v(0, 0).move_towards(v(3, 4), Fixed::from_int(10)), v(3, 4));
    }

    #[test]
    fn move_towards_axis_aligned_step_is_exact() {
        assert_eq!(
            v(0, 0).move_towards(v(100, 0), Fixed::from_int(10)),
            v(10, 0)
        );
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
