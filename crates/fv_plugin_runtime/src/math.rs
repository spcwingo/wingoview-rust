//! Remaining fixed-point trigonometric and square-root helpers.

use crate::{fract_div, fract_mul, integer_sqrt};

const OCTANT: u32 = 51_472;
const PI: i32 = 205_888;
const HALF_PI: i32 = 102_944;
const ATAN_THRESHOLD: u32 = 0x1a82_799a;
const ATAN_SCALE: i32 = 0x4000_0be5;

const SIN_POLYNOMIAL: [i32; 5] = [
    0x0017_1dbd,
    0xfe5f_e81c_u32 as i32,
    0x1111_0135,
    0xaaaa_da3e_u32 as i32,
    0x7fff_e836,
];
const COS_POLYNOMIAL: [i32; 6] = [
    0xfffb_6075_u32 as i32,
    0x0068_05e6,
    0xfa4f_ab52_u32 as i32,
    0x2aaa_8af3,
    0x8000_2f94_u32 as i32,
    0x4000_0000,
];
const ATAN_POLYNOMIAL: [i32; 5] = [
    0x071c_71c7,
    0xf6db_6db7_u32 as i32,
    0x0ccc_cccd,
    0xeaaa_aaab_u32 as i32,
    0x4000_0000,
];

fn horner(square: i32, coefficients: &[i32]) -> i32 {
    let mut accumulator = coefficients[0];
    for coefficient in &coefficients[1..] {
        accumulator = fract_mul(square, accumulator).wrapping_add(*coefficient);
    }
    accumulator
}

/// Floor of an unsigned 32-bit integer square root.
pub fn long_sqrt(value: u32) -> u32 {
    integer_sqrt(value as u64)
}

/// Square root of a 30-bit fraction.
pub fn frac_sqrt(value: i32) -> u32 {
    integer_sqrt((value as u32 as u64) << 30)
}

/// Sine of a 16.16 radian angle, returned as a 30-bit fraction.
pub fn frac_sin(value: i32) -> i32 {
    let mut angle = value as u32;
    let mut quadrant_offset = 0_u32;
    if value < 0 {
        angle = angle.wrapping_neg();
        quadrant_offset = 4;
    }
    let quadrant = (angle / OCTANT).wrapping_add(quadrant_offset) & 7;
    let mut remainder = angle % OCTANT;
    if quadrant & 1 != 0 {
        remainder = OCTANT - remainder;
    }
    let angle = (remainder << 13) as i32;
    let square = fract_mul(angle, angle);
    let cosine = matches!(quadrant, 1 | 2 | 5 | 6);
    let mut result = if cosine {
        horner(square, &COS_POLYNOMIAL)
    } else {
        fract_mul(horner(square, &SIN_POLYNOMIAL), angle)
    };
    if quadrant >= 4 {
        result = result.wrapping_neg();
    }
    result
}

/// Cosine of a 16.16 radian angle, returned as a 30-bit fraction.
pub fn frac_cos(value: i32) -> i32 {
    frac_sin(value.wrapping_add((OCTANT * 2) as i32))
}

/// Two-argument arctangent returning a 16.16 radian angle.
pub fn fix_atan2(first: i32, second: i32) -> i32 {
    let mut sign_mask = 0x00ff_u16;
    let mut second = second as u32;
    if (second as i32) < 0 {
        sign_mask = 0xff00;
        second = second.wrapping_neg();
    }
    let mut first_mask = 0x0ff0_u16;
    let mut first = first as u32;
    if (first as i32) < 0 {
        first_mask = 0xf00f;
        first = first.wrapping_neg();
    }

    let mut quadrant_mask = 0xc3c3_u16;
    let (numerator, denominator) = if first < second {
        quadrant_mask = 0x3c3c;
        (first, second)
    } else {
        (second, first)
    };
    let mut ratio = fract_div(numerator as i32, denominator as i32) as u32;
    let mut transform_mask = 0x9999_u16;
    if ratio > ATAN_THRESHOLD {
        let square = fract_mul(ratio as i32, ratio as i32);
        let root = frac_sqrt(square.wrapping_add(0x4000_0000)) as i32;
        ratio = fract_div(root.wrapping_add(0xc000_0000u32 as i32), ratio as i32) as u32;
        transform_mask = 0x6666;
    }

    let mask = sign_mask & first_mask & quadrant_mask & transform_mask;
    let square = fract_mul(ratio as i32, ratio as i32);
    let mut result = fract_mul(horner(square, &ATAN_POLYNOMIAL), ratio as i32);
    result = fract_mul(result, ATAN_SCALE);
    if mask & 0x9999 == 0 {
        result = result.wrapping_mul(2);
    }
    result >>= 14;
    if mask & 0xc3c3 == 0 {
        result = HALF_PI.wrapping_sub(result);
    }
    if mask & 0x0ff0 == 0 {
        result = PI.wrapping_sub(result);
    }
    if mask & 0x00ff == 0 {
        result = result.wrapping_neg();
    }
    result
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn LongSqrt(value: u32) -> u32 {
    long_sqrt(value)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn FracSqrt(value: i32) -> u32 {
    frac_sqrt(value)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn FracSin(value: i32) -> i32 {
    frac_sin(value)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn FracCos(value: i32) -> i32 {
    frac_cos(value)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn FixATan2(first: i32, second: i32) -> i32 {
    fix_atan2(first, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_square_roots_match_reference() {
        for (value, expected) in [
            (0, 0),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 2),
            (15, 3),
            (16, 4),
            (17, 4),
            (0x7fff_ffff, 0xb504),
            (0x8000_0000, 0xb504),
            (0xffff_ffff, 0xffff),
        ] {
            assert_eq!(LongSqrt(value), expected, "{value:08x}");
        }
    }

    #[test]
    fn fractional_square_roots_match_reference() {
        for (value, expected) in [
            (0, 0),
            (1, 0x8000),
            (2, 0xb504),
            (0x4000_0000, 0x4000_0000),
            (0x3fff_ffff, 0x3fff_ffff),
            (0x7fff_ffff, 0x5a82_7999),
            (0x8000_0000u32 as i32, 0x5a82_7999),
            (-1, 0x7fff_ffff),
        ] {
            assert_eq!(FracSqrt(value), expected, "{value:08x}");
        }
    }

    #[test]
    fn trigonometry_matches_reference() {
        for (angle, sine, cosine) in [
            (0, 0, 0x4000_0000),
            (1, 0x3fff, 0x4000_0000),
            (-1, 0xffff_c001u32 as i32, 0x4000_0000),
            (51472, 0x2d41_3ccd, 0x2d41_3cce),
            (-51472, 0xd2be_c333u32 as i32, 0x2d41_3ccd),
            (102944, 0x4000_0000, 0),
            (-102944, 0xc000_0000u32 as i32, 0),
            (154416, 0x2d41_3cce, 0xd2be_c333u32 as i32),
            (-154416, 0xd2be_c332u32 as i32, 0xd2be_c333u32 as i32),
            (205888, 0, 0xc000_0000u32 as i32),
            (-205888, 0, 0xc000_0000u32 as i32),
            (411776, 0, 0x4000_0000),
            (-411776, 0, 0x4000_0000),
            (65536, 0x35da_a2b1, 0x2294_5a21),
            (-65536, 0xca25_5d4fu32 as i32, 0x2294_5a21),
            (0x7fff_ffff, 0x38e9_55fd, 0x1d46_36c9),
        ] {
            assert_eq!(FracSin(angle), sine, "sin {angle:08x}");
            assert_eq!(FracCos(angle), cosine, "cos {angle:08x}");
        }
    }

    #[test]
    fn atan2_matches_reference() {
        for (first, second, expected) in [
            (0, 0, 0xb3a6),
            (1, 0, 0),
            (-1, 0, 0x32440),
            (0, 1, 0x19220),
            (0, -1, 0xfffe_6de0u32 as i32),
            (1, 1, 0xc910),
            (-1, 1, 0x25b30),
            (1, -1, 0xffff_36f0u32 as i32),
            (-1, -1, 0xfffd_a4d0u32 as i32),
            (65536, 65536, 0xc910),
            (65536, -65536, 0xffff_36f0u32 as i32),
            (-65536, 65536, 0x25b30),
            (-65536, -65536, 0xfffd_a4d0u32 as i32),
            (65536, 0, 0),
            (0, 65536, 0x19220),
            (0x7fff_ffff, 1, 0),
            (1, 0x7fff_ffff, 0x19220),
            (65536, 131072, 0x11b6f),
            (131072, 65536, 0x76b1),
        ] {
            assert_eq!(
                FixATan2(first, second),
                expected,
                "{first:08x}, {second:08x}"
            );
        }
    }
}
