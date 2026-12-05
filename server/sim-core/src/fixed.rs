use std::ops::{Add, Div, Mul, Neg, Sub};

/// Q32.32 fixed-point number stored in an `i64`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fixed(i64);

impl Fixed {
    pub const FRAC_BITS: u32 = 32;
    pub const ZERO: Fixed = Fixed(0);
    pub const ONE: Fixed = Fixed(1 << Self::FRAC_BITS);

    pub const fn from_int(n: i32) -> Fixed {
        Fixed((n as i64) << Self::FRAC_BITS)
    }

    pub const fn from_raw(raw: i64) -> Fixed {
        Fixed(raw)
    }

    pub const fn raw(self) -> i64 {
        self.0
    }

    /// `num / den`, truncated toward zero. Panics if `den` is zero or the result overflows.
    pub fn from_ratio(num: i64, den: i64) -> Fixed {
        let q = ((num as i128) << Self::FRAC_BITS) / den as i128;
        Fixed(i64::try_from(q).expect("fixed-point overflow"))
    }

    /// Square root, rounded down. Panics on negative input.
    pub fn sqrt(self) -> Fixed {
        assert!(self.0 >= 0, "sqrt of a negative fixed-point number");
        // isqrt of a 64-bit value shifted by 32 is below 2^48, so it always fits in i64.
        Fixed(((self.0 as u128) << Self::FRAC_BITS).isqrt() as i64)
    }
}

impl Add for Fixed {
    type Output = Fixed;
    fn add(self, rhs: Fixed) -> Fixed {
        Fixed(self.0 + rhs.0)
    }
}

impl Sub for Fixed {
    type Output = Fixed;
    fn sub(self, rhs: Fixed) -> Fixed {
        Fixed(self.0 - rhs.0)
    }
}

impl Neg for Fixed {
    type Output = Fixed;
    fn neg(self) -> Fixed {
        Fixed(-self.0)
    }
}

impl Mul for Fixed {
    type Output = Fixed;
    fn mul(self, rhs: Fixed) -> Fixed {
        let p = (self.0 as i128 * rhs.0 as i128) >> Self::FRAC_BITS;
        Fixed(i64::try_from(p).expect("fixed-point overflow"))
    }
}

impl Div for Fixed {
    type Output = Fixed;
    fn div(self, rhs: Fixed) -> Fixed {
        Fixed::from_ratio(self.0, rhs.0)
    }
}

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
        assert_eq!(
            Fixed::from_int(7) / Fixed::from_int(2),
            Fixed::from_ratio(7, 2)
        );
        assert_eq!(
            Fixed::from_int(-3) * Fixed::from_ratio(1, 2),
            Fixed::from_ratio(-3, 2)
        );
        assert_eq!(Fixed::from_int(4) - Fixed::from_int(6), -Fixed::from_int(2));
    }

    #[test]
    fn multiplication_rounds_toward_negative_infinity() {
        assert_eq!(
            Fixed::from_raw(1) * Fixed::from_ratio(1, 2),
            Fixed::from_raw(0)
        );
        assert_eq!(
            Fixed::from_raw(-1) * Fixed::from_ratio(1, 2),
            Fixed::from_raw(-1)
        );
    }

    #[test]
    fn division_truncates_toward_zero() {
        assert_eq!(Fixed::from_raw(3) / Fixed::from_int(2), Fixed::from_raw(1));
        assert_eq!(
            Fixed::from_raw(-3) / Fixed::from_int(2),
            Fixed::from_raw(-1)
        );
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
    #[should_panic(expected = "overflow")]
    fn addition_overflow_panics() {
        let _ = Fixed::from_raw(i64::MAX) + Fixed::from_raw(1);
    }

    #[test]
    #[should_panic(expected = "negative")]
    fn sqrt_of_negative_panics() {
        let _ = Fixed::from_int(-1).sqrt();
    }
}
