//! The PHP twin's number semantics: `round()` in every [`RoundingMode`], the change and
//! percentage calculations, and how PHP writes a float (the wire format depends on all three).

use crate::RoundingMode;

/// `value` rounded to `precision` decimal places (negative: tens, hundreds, …), exactly as PHP
/// 8.4's `round()` does it, including its pre-rounding fix (`round(0.285, 2)` is `0.29`).
///
/// ```
/// use metrics_for_rust_laravel::{RoundingMode, math};
///
/// assert_eq!(math::round(0.285, 2, RoundingMode::HalfAwayFromZero), 0.29);
/// assert_eq!(math::round(2.5, 0, RoundingMode::HalfEven), 2.0);
/// assert_eq!(math::round(1234.5678, -2, RoundingMode::HalfAwayFromZero), 1200.0);
/// ```
#[must_use]
pub fn round(value: f64, precision: i32, mode: RoundingMode) -> f64 {
    if !value.is_finite() || value == 0.0 {
        return value;
    }

    let places = precision.max(i32::MIN + 1);
    let exponent = power_of_ten(places.unsigned_abs());
    let scaled = if places > 0 { value * exponent } else { value / exponent };

    // The integral part may be off by one as a decimal number (0.285 * 100 is
    // 28.499999999999996): the next integer is used when it is the exact value.
    let (mut integral, next) = if value >= 0.0 {
        let integral = scaled.floor();
        (integral, integral + 1.0)
    } else {
        let integral = scaled.ceil();
        (integral, integral - 1.0)
    };
    let restored = if places > 0 { next / exponent } else { next * exponent };
    #[allow(clippy::float_cmp)] // PHP compares the floats exactly.
    if restored == value {
        integral = next;
    }

    // Beyond a double's precision, rounding is pointless.
    if integral.abs() >= 1e16 {
        return value;
    }

    let integral = round_helper(integral, value, exponent, places, mode);

    if places.unsigned_abs() < 23 {
        return if places > 0 {
            integral / exponent
        } else {
            integral * exponent
        };
    }

    // PHP formats the value with `%15fe%d` and parses it back for very large exponents.
    format!("{integral:.6}e{}", -places)
        .parse::<f64>()
        .ok()
        .filter(|rounded| rounded.is_finite())
        .unwrap_or(value)
}

/// The change from `previous` to `current` as a percentage of the previous value's size, so
/// its sign always says which way the value moved (from -100 to -50 is +50 %). From zero, any
/// rise is +100 % and any fall -100 %. Rounded like [`round`].
#[must_use]
pub fn change_percentage(current: f64, previous: f64, precision: i32, mode: RoundingMode) -> f64 {
    let change = if previous == 0.0 {
        match current.partial_cmp(&0.0) {
            Some(std::cmp::Ordering::Greater) => 100.0,
            Some(std::cmp::Ordering::Less) => -100.0,
            _ => 0.0,
        }
    } else {
        ((current - previous) / previous.abs()) * 100.0
    };

    round(change, precision, mode)
}

/// `current` as a percentage of `max`. A zero `max` is 100 % for a positive value and 0 %
/// otherwise. Rounded like [`round`].
#[must_use]
pub fn percentage(current: f64, max: f64, precision: i32, mode: RoundingMode) -> f64 {
    let result = if max == 0.0 {
        if current > 0.0 { 100.0 } else { 0.0 }
    } else {
        (current / max) * 100.0
    };

    round(result, precision, mode)
}

/// `10^power`, exact up to `10^22` like PHP's lookup table.
fn power_of_ten(power: u32) -> f64 {
    const POWERS: [f64; 23] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19,
        1e20, 1e21, 1e22,
    ];

    usize::try_from(power)
        .ok()
        .and_then(|index| POWERS.get(index).copied())
        .unwrap_or_else(|| 10f64.powf(f64::from(power)))
}

/// PHP's `php_round_helper`: rounds the integral part of the scaled value in `mode`.
fn round_helper(integral: f64, value: f64, exponent: f64, places: i32, mode: RoundingMode) -> f64 {
    let value_abs = value.abs();
    let away = integral + 1f64.copysign(integral);
    let unscale = |number: f64| {
        if places > 0 {
            number / exponent
        } else {
            number * exponent
        }
    };
    let basic_edge = || unscale(integral + 0.5f64.copysign(integral)).abs();
    let zero_edge = || unscale(integral).abs();

    #[allow(clippy::float_cmp)] // PHP compares the floats exactly.
    match mode {
        RoundingMode::HalfAwayFromZero => {
            if value_abs >= basic_edge() {
                away
            } else {
                integral
            }
        }
        RoundingMode::HalfTowardsZero => {
            if value_abs > basic_edge() {
                away
            } else {
                integral
            }
        }
        RoundingMode::PositiveInfinity => {
            if value > 0.0 && value_abs > zero_edge() {
                integral + 1.0
            } else {
                integral
            }
        }
        RoundingMode::NegativeInfinity => {
            if value < 0.0 && value_abs > zero_edge() {
                integral - 1.0
            } else {
                integral
            }
        }
        RoundingMode::TowardsZero => integral,
        RoundingMode::AwayFromZero => {
            if value_abs > zero_edge() {
                away
            } else {
                integral
            }
        }
        RoundingMode::HalfEven | RoundingMode::HalfOdd => {
            let edge = basic_edge();
            if value_abs > edge {
                return away;
            }
            if value_abs == edge {
                let even = integral % 2.0 == 0.0;
                if even != (mode == RoundingMode::HalfEven) {
                    return away;
                }
            }
            integral
        }
    }
}

/// How PHP's `json_encode()` writes a float (`serialize_precision = -1`): the shortest digits
/// that read back as the same float, no `.0` on a whole number, and an exponent (`1.0e+17`)
/// outside `1e-4 ..< 1e17`.
pub(crate) fn json_float(value: f64) -> String {
    let (digits, exponent) = shortest_digits(value);
    gcvt(value.is_sign_negative(), &digits, exponent, 17, 'e')
}

/// How PHP casts a float to a string (`precision = 14`), as an array key does: `30.25`, `1`,
/// `1.0E+15`.
pub(crate) fn string_float(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let formatted = format!("{:.13e}", value.abs());
    let (mantissa, exponent) = formatted.split_once('e').unwrap_or((&formatted, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    gcvt(value.is_sign_negative(), digits, exponent.parse().unwrap_or(0), 14, 'E')
}

/// The shortest round-trip digits of `value` and its decimal exponent (`1.5e-7` → `15`, -7).
fn shortest_digits(value: f64) -> (String, i32) {
    let formatted = format!("{:e}", value.abs());
    let (mantissa, exponent) = formatted.split_once('e').unwrap_or((&formatted, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    (digits, exponent.parse().unwrap_or(0))
}

/// Zend's `zend_gcvt`: `digits` (no leading zeros) times `10^exponent`, fixed-point unless the
/// decimal point falls more than `max_digits` right or three places left of the digits.
fn gcvt(negative: bool, digits: &str, exponent: i32, max_digits: i32, marker: char) -> String {
    let sign = if negative { "-" } else { "" };
    if digits.chars().all(|digit| digit == '0') {
        return format!("{sign}0");
    }

    let point = exponent + 1;
    if point < -3 || point > max_digits {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent_sign = if point - 1 < 0 { '-' } else { '+' };
        return format!(
            "{sign}{first}.{rest}{marker}{exponent_sign}{}",
            (point - 1).unsigned_abs()
        );
    }

    let count = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    if point <= 0 {
        let zeros = "0".repeat(usize::try_from(-point).unwrap_or(0));
        return format!("{sign}0.{zeros}{digits}");
    }
    if point >= count {
        let zeros = "0".repeat(usize::try_from(point - count).unwrap_or(0));
        return format!("{sign}{digits}{zeros}");
    }
    let (whole, fraction) = digits.split_at(usize::try_from(point).unwrap_or(0));
    format!("{sign}{whole}.{fraction}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_are_written_as_php_writes_them() {
        for (value, json, string) in [
            (15.0, "15", "15"),
            (1e17, "1.0e+17", "1.0E+17"),
            (1e16, "10000000000000000", "1.0E+16"),
            (0.000_01, "1.0e-5", "1.0E-5"),
            (0.0001, "0.0001", "0.0001"),
            (1.5e-7, "1.5e-7", "1.5E-7"),
            (0.1 + 0.2, "0.30000000000000004", "0.3"),
            (-0.0, "-0", "-0"),
            (1e25, "1.0e+25", "1.0E+25"),
            (
                123_456_789_012_345_680.0,
                "1.2345678901234568e+17",
                "1.2345678901235E+17",
            ),
            (-30.25, "-30.25", "-30.25"),
            (653.21, "653.21", "653.21"),
        ] {
            assert_eq!(json_float(value), json, "json {value}");
            assert_eq!(string_float(value), string, "string {value}");
        }
    }

    #[test]
    fn huge_precisions_round_through_text() {
        assert!((round(1.5, 30, RoundingMode::HalfAwayFromZero) - 1.5).abs() < f64::EPSILON);
        assert!(round(f64::NAN, 2, RoundingMode::HalfAwayFromZero).is_nan());
        assert!((round(1e20, 2, RoundingMode::HalfAwayFromZero) - 1e20).abs() < f64::EPSILON);
    }
}
