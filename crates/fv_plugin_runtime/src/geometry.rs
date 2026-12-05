//! Fixed-point slope, angle, and lookup-table hypotenuse helpers.

use crate::{fix_round, fix_to_float, float_to_fix};

const DEGREES_TO_RADIANS: f64 = 0.017_453_292_52;
const RADIANS_TO_DEGREES: f64 = 57.295_779_51;
const HYPOT_TABLE_ENTRIES: usize = 257;

/// Generate the original 257-entry `0x4000`-scale hypotenuse table.
pub fn init_hypot_table(table: &mut [u16; HYPOT_TABLE_ENTRIES]) {
    for (index, entry) in table.iter_mut().enumerate() {
        let ratio = index as f64 / 256.0;
        *entry = (16_384.0 * (1.0 + ratio * ratio).sqrt() + 0.5).floor() as u16;
    }
}

/// Calculate a hypotenuse through the original lookup-table approximation.
pub fn hypot(table: &[u16; HYPOT_TABLE_ENTRIES], x: i32, y: i32) -> i64 {
    let mut left = if x < 0 { x.wrapping_neg() } else { x };
    let mut right = if y < 0 { y.wrapping_neg() } else { y };
    if left < right {
        core::mem::swap(&mut left, &mut right);
    }
    if left == 0 {
        return 0;
    }
    let ratio = (right.wrapping_shl(8) as i64 / left as i64) as i32;
    let index = ratio.clamp(0, 0x100) as usize;
    (table[index] as i64 * left as i64) >> 14
}

/// Convert a signed angle in degrees to a negative-tangent 16.16 fixed slope.
pub fn slope_from_angle(angle: i16) -> u32 {
    float_to_fix(-(angle as f64 * DEGREES_TO_RADIANS).tan()) as u32
}

/// Convert a 16.16 fixed slope to the original degree representation.
pub fn angle_from_slope(slope: i32) -> u32 {
    let degrees = (-fix_to_float(slope)).atan() * RADIANS_TO_DEGREES;
    let rounded = fix_round(float_to_fix(degrees) as u32);
    let angle = (rounded as u16) as u32;
    if (rounded as i16) < 0 {
        angle + 0xb4
    } else {
        angle
    }
}

/// Populate a caller-owned 257-entry table.
///
/// # Safety
/// `table` must be valid for 257 mutable `u16` entries.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn InitHypotTable(table: *mut u16) {
    let table = unsafe { &mut *table.cast::<[u16; HYPOT_TABLE_ENTRIES]>() };
    init_hypot_table(table);
}

/// Lookup-table hypotenuse C ABI.
///
/// # Safety
/// `table` must point to 257 initialized `u16` entries.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Hypot(table: *const u16, x: i32, y: i32) -> i64 {
    let table = unsafe { &*table.cast::<[u16; HYPOT_TABLE_ENTRIES]>() };
    hypot(table, x, y)
}

/// Signed-degree to fixed-slope stdcall ABI.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn SlopeFromAngle(angle: i16) -> u32 {
    slope_from_angle(angle)
}

/// Fixed-slope to degree stdcall ABI.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "system" fn AngleFromSlope(slope: i32) -> u32 {
    angle_from_slope(slope)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HYPOT_TABLE_FNV1A64: u64 = 0x5655_34cd_93e0_5f6b;

    fn reference_table() -> [u16; HYPOT_TABLE_ENTRIES] {
        let mut table = [0_u16; HYPOT_TABLE_ENTRIES];
        unsafe { InitHypotTable(table.as_mut_ptr()) }
        table
    }

    #[test]
    fn table_matches_all_reference_entries() {
        let table = reference_table();
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for value in table {
            for byte in value.to_le_bytes() {
                hash ^= byte as u64;
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
        }
        assert_eq!(hash, HYPOT_TABLE_FNV1A64);
        assert_eq!(
            [
                table[0], table[1], table[2], table[3], table[4], table[7], table[8], table[128],
                table[255], table[256]
            ],
            [
                16384, 16384, 16384, 16385, 16386, 16390, 16392, 18318, 23125, 23170
            ]
        );
    }

    #[test]
    fn hypot_matches_reference_vectors() {
        let table = reference_table();
        for (x, y, expected) in [
            (3, 4, 5),
            (-3, 4, 5),
            (0, 0, 0),
            (256, 0, 256),
            (0, 256, 256),
            (256, 256, 362),
            (100, 200, 223),
            (-100, -200, 223),
            (1, 1, 1),
            (65535, 65535, 92678),
        ] {
            assert_eq!(unsafe { Hypot(table.as_ptr(), x, y) }, expected, "{x}, {y}");
        }
    }

    #[test]
    fn slopes_match_reference_vectors() {
        for (angle, expected) in [
            (0, 0x0000_0000),
            (1, 0xffff_fb89),
            (30, 0xffff_6c33),
            (45, 0xffff_0000),
            (90, 0x7fff_ffff),
            (135, 0x0000_ffff),
            (180, 0x0000_0000),
            (225, 0xffff_0000),
            (270, 0x7fff_ffff),
            (315, 0x0000_ffff),
            (359, 0x0000_0477),
            (-1, 0x0000_0477),
            (-45, 0x0001_0000),
            (-90, 0x8000_0000),
            (-180, 0x0000_0000),
            (360, 0x0000_0000),
        ] {
            assert_eq!(SlopeFromAngle(angle), expected, "angle {angle}");
        }
    }

    #[test]
    fn angles_match_reference_vectors() {
        for (slope, expected) in [
            (0, 0x0000_0000),
            (0x0000_8000, 0x0001_0098),
            (0x0001_0000, 0x0001_0086),
            (0x0002_0000, 0x0001_0074),
            (-0x0001_0000, 0x0000_002d),
            (-0x0002_0000, 0x0000_003f),
            (0x7fff_0000, 0x0001_0059),
            (i32::MIN, 0x0000_005a),
            (-0x8000, 0x0000_001b),
        ] {
            assert_eq!(AngleFromSlope(slope), expected, "slope {slope:08x}");
        }
    }
}
