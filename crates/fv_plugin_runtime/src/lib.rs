//! Native Linux implementations of deterministic Adobe `Plugin.dll` helpers.
//!
//! These functions are for plugins compiled for the host platform. They do not
//! make existing Windows `.8bf` binaries executable on Linux.

mod fs;
mod geometry;
mod math;
mod memory;
mod random;
mod rect;
mod filter_factory;
mod scalar;

/// Signed 16.16 fixed-point ratio with the original divide-by-zero behavior.
pub const fn fix_ratio(numerator: i16, denominator: i16) -> u32 {
    if denominator == 0 {
        return if numerator < 0 { 0x8000_0000 } else { u32::MAX };
    }
    (((numerator as i64) << 16) / denominator as i64) as u32
}

/// Signed 16.16 fixed-point multiplication, including carry/sign behavior.
pub const fn fix_mul(left: i32, right: i32) -> i32 {
    let product = (left as i64).wrapping_mul(right as i64);
    let adjusted = if product < 0 {
        product.wrapping_add(0xffff)
    } else {
        product
    };
    let high = (adjusted >> 32) as u32;
    let low = adjusted as u32;
    let shifted = (low >> 15) | (high << 17);
    ((shifted >> 1) | ((high >> 31) << 31)) as i32
}

/// Round a 16.16 fixed-point value to an integer using DLL-compatible overflow behavior.
pub const fn fix_round(value: u32) -> i32 {
    let signed = value as i32;
    if signed < 0 {
        let adjusted = if value > 0x8000_8000 {
            value.wrapping_sub(0x8000)
        } else {
            value
        };
        (adjusted as i32) >> 16
    } else if value < 0x7fff_8000 {
        (value.wrapping_add(0x8000) as i32) >> 16
    } else {
        signed >> 16
    }
}

fn legacy_sqrt(mut low: u32, mut high: u32) -> u32 {
    let mut root = 0x4000_0000_u32;
    let mut remaining_bytes = 8;
    while high >> 24 == 0 {
        high = (high << 4) | (low >> 28);
        root >>= 4;
        low <<= 4;
        remaining_bytes -= 1;
        if remaining_bytes == 0 {
            return 0;
        }
    }

    let mut trial = root << 1;
    loop {
        trial = trial.wrapping_sub(root);
        let mut remainder = high.wrapping_sub(trial);
        if high < trial {
            remainder = remainder.wrapping_add(trial);
        } else {
            trial = trial.wrapping_add(root << 1);
        }
        let carry = low >> 31;
        low <<= 1;
        high = (remainder << 1) | carry;
        let done = root & 1;
        root >>= 1;
        if done != 0 {
            break;
        }
    }

    let lower = trial.wrapping_sub(1);
    let rounding = (low < 0x8000_0000) as u32;
    if high < lower || high.wrapping_sub(lower) < rounding {
        lower
    } else {
        trial
    }
}

/// Square root of a 16.16 fixed-point value, evaluated as a 48-bit integer.
pub fn fix_sqrt(value: i32) -> u32 {
    integer_sqrt(u64::from(value as u32) << 16)
}

/// Pack bytes using the original `PackBits` state machine.
///
/// The returned count is the encoded byte length. Compatibility includes the
/// original's invalid header behavior for repeated runs longer than 128 bytes.
pub fn pack_bits(input: &[u8], output: &mut [u8]) -> usize {
    let length = input.len() as i16;
    let mut source = 0_usize;
    let mut destination = 0_usize;
    let mut processed = 0_i16;
    let mut written = 0_i16;

    while processed < length {
        let remaining = length - processed;
        let mut run = 1_u16;
        while run < remaining as u16 && input[source] == input[source + run as usize] {
            run += 1;
        }

        if run >= 3 {
            output[destination] = 1_u16.wrapping_sub(run) as u8;
            output[destination + 1] = input[source];
            source += run as usize;
            destination += 2;
            written += 2;
            processed += run as i16;
            continue;
        }

        let mut literal = 1_u16;
        let total_minus_two = length - 2;
        if processed + 1 < total_minus_two {
            let mut lookahead = 1_i16;
            loop {
                if input[source + lookahead as usize] == input[source + lookahead as usize + 1]
                    && input[source + lookahead as usize] == input[source + lookahead as usize + 2]
                {
                    break;
                }
                literal += 1;
                lookahead = literal as i16;
                if processed + lookahead >= total_minus_two {
                    break;
                }
            }
        }
        if total_minus_two <= processed + literal as i16 {
            literal = remaining as u16;
        }

        output[destination] = (literal - 1) as u8;
        destination += 1;
        for _ in 0..literal {
            output[destination] = input[source];
            source += 1;
            destination += 1;
        }
        written += 1 + literal as i16;
        processed += literal as i16;
    }

    written as usize
}

/// Unpack a `PackBits` stream and return `(bytes_consumed, bytes_produced)`.
pub fn unpack_bits(input: &[u8], output: &mut [u8], expected: usize) -> (usize, usize) {
    let mut consumed = 0_usize;
    let mut produced = 0_usize;

    while produced < expected {
        let header = input[consumed] as i8;
        consumed += 1;
        if header < 0 {
            let count = (1_i16 - header as i16) as usize;
            let value = input[consumed];
            consumed += 1;
            for _ in 0..count {
                output[produced] = value;
                produced += 1;
            }
        } else {
            let count = header as usize + 1;
            for _ in 0..count {
                output[produced] = input[consumed];
                produced += 1;
                consumed += 1;
            }
        }
    }

    (consumed, produced)
}

/// C ABI for `FixRatio` used by native plugins.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FixRatio(numerator: i16, denominator: i16) -> u32 {
    fix_ratio(numerator, denominator)
}

/// C ABI for `FixMul` used by native plugins.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FixMul(left: i32, right: i32) -> i32 {
    fix_mul(left, right)
}

/// C ABI for `FixRound` used by native plugins.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FixRound(value: u32) -> i32 {
    fix_round(value)
}

/// C ABI for `FixSqrt` used by native plugins.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FixSqrt(value: i32) -> u32 {
    fix_sqrt(value)
}

/// C ABI for `PackBits` used by native plugins.
///
/// # Safety
/// `source` and `destination` must point to two mutable pointer slots. Their
/// buffers must be valid for `length` input bytes and `2 * length + 2` output
/// bytes respectively. A negative length performs no encoding but still moves
/// the source pointer backwards, matching the original DLL.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PackBits(source: *mut *mut u8, destination: *mut *mut u8, length: i16) {
    let source_start = unsafe { *source };
    let destination_start = unsafe { *destination };
    if length > 0 {
        let count = length as usize;
        let input = unsafe { core::slice::from_raw_parts(source_start, count) };
        let output = unsafe { core::slice::from_raw_parts_mut(destination_start, count * 2 + 2) };
        let written = pack_bits(input, output);
        unsafe { *destination = destination_start.add(written) };
    }
    unsafe { *source = source_start.offset(length as isize) };
}

/// C ABI for `UnpackBits` used by native plugins.
///
/// # Safety
/// `source` and `destination` must point to two mutable pointer slots. The
/// source buffer must contain a complete encoded stream, and the destination
/// must have room for `length` decoded bytes. The encoded buffer must remain
/// readable through the final literal or repeated run.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn UnpackBits(source: *mut *mut u8, destination: *mut *mut u8, length: i16) {
    if length <= 0 {
        return;
    }
    let count = length as usize;
    let source_start = unsafe { *source };
    let destination_start = unsafe { *destination };
    let input = unsafe { core::slice::from_raw_parts(source_start, count * 2 + 2) };
    let output = unsafe { core::slice::from_raw_parts_mut(destination_start, count) };
    let (consumed, produced) = unpack_bits(input, output, count);
    unsafe { *source = source_start.add(consumed) };
    unsafe { *destination = destination_start.add(produced) };
}

/// Convert 16.16 fixed point to 30-bit fractional representation.
pub const fn fix_to_fract(value: u32) -> u32 {
    ((value & 0x1ffff) << 14) | (value & 0x80000000)
}

/// Truncate 16.16 fixed point to an integer.
pub const fn fix_to_long(value: i32) -> i32 {
    value >> 16
}

/// Convert an integer to 16.16 fixed point.
pub const fn long_to_fix(value: i32) -> i32 {
    value << 16
}

/// Convert a 30-bit fraction to 16.16 fixed point.
pub const fn fract_to_fix(value: i32) -> i32 {
    value >> 14
}

/// Convert 16.16 fixed point to floating point.
pub fn fix_to_float(value: i32) -> f64 {
    value as f64 / 65536.0
}

/// Convert a 30-bit fraction to floating point.
pub fn fract_to_float(value: i32) -> f64 {
    value as f64 / 1073741824.0
}

/// Convert an integer to floating point.
pub fn long_to_float(value: i32) -> f64 {
    value as f64
}

/// Truncate a floating-point value with DLL-compatible NaN and saturation behavior.
pub fn float_to_long(value: f64) -> i32 {
    if value.is_nan() || value >= i32::MAX as f64 {
        i32::MAX
    } else if value <= i32::MIN as f64 {
        i32::MIN
    } else {
        value as i32
    }
}

/// Convert floating point to 16.16 fixed point.
pub fn float_to_fix(value: f64) -> i32 {
    if value.is_finite() {
        float_to_long(value * 65536.0) as u32 as i32
    } else {
        0
    }
}

/// Convert floating point to a 30-bit fraction.
pub fn float_to_fract(value: f64) -> i32 {
    if value.is_finite() {
        float_to_long(value * 1073741824.0) as u32 as i32
    } else {
        0
    }
}

const fn divide_saturated(numerator: i32, denominator: i32, shift: u32) -> i32 {
    let negative = (numerator < 0) ^ (denominator < 0);
    let numerator = numerator.wrapping_abs() as u32;
    let denominator = denominator.wrapping_abs() as u32;
    if (numerator >> (32 - shift)) < denominator {
        let quotient = ((numerator as u64) << shift) / denominator as u64;
        if quotient <= i32::MAX as u64 {
            let signed = if negative {
                -(quotient as i64)
            } else {
                quotient as i64
            };
            return signed as i32;
        }
    }
    if negative { i32::MIN } else { i32::MAX }
}

/// Divide two 16.16 fixed-point values with sign saturation.
pub const fn fix_div(numerator: i32, denominator: i32) -> i32 {
    divide_saturated(numerator, denominator, 16)
}

/// Divide two 30-bit fractions with sign saturation.
pub const fn fract_div(numerator: i32, denominator: i32) -> i32 {
    divide_saturated(numerator, denominator, 30)
}

/// Multiply two signed 16-bit values.
pub const fn short_mul(left: i16, right: i16) -> i32 {
    left as i32 * right as i32
}

/// Multiply two 30-bit fractions, including carry/sign behavior.
pub const fn fract_mul(left: i32, right: i32) -> i32 {
    let product = (left as i64).wrapping_mul(right as i64);
    let adjusted = if product < 0 {
        product.wrapping_add(0x3fffffff)
    } else {
        product
    };
    let high = (adjusted >> 32) as u32;
    let low = adjusted as u32;
    let shifted = (low >> 29) | (high << 3);
    ((shifted >> 1) | ((high >> 31) << 31)) as i32
}

/// Signed 64-bit multiplication.
pub const fn long_mul(left: i32, right: i32) -> i64 {
    (left as i64).wrapping_mul(right as i64)
}

/// Floor of the square root of an unsigned 64-bit value.
fn integer_sqrt(value: u64) -> u32 {
    if value < 2 {
        return value as u32;
    }
    let bits = 64 - value.leading_zeros();
    let mut root = 1_u64 << bits.div_ceil(2);
    loop {
        let next = (root + value / root) / 2;
        if next >= root {
            return root as u32;
        }
        root = next;
    }
}

/// Integer hypotenuse with the original wrapping signed-64-bit sum.
///
/// The original digit routine only normalizes sums whose most significant
/// byte is present (>= 2^56); smaller sums use the exact integer square root.
pub fn long_hypot(left: i32, right: i32) -> u32 {
    let sum = (left as i64)
        .wrapping_mul(left as i64)
        .wrapping_add((right as i64).wrapping_mul(right as i64));
    if sum >= 1 << 56 {
        legacy_sqrt(sum as u32, (sum >> 32) as u32)
    } else {
        integer_sqrt(sum as u64)
    }
}

/// Integer hypotenuse for signed 16-bit inputs.
pub fn short_hypot(left: i16, right: i16) -> u32 {
    long_hypot(left as i32, right as i32)
}

macro_rules! export_i32_unary {
    ($name:ident, $inner:ident) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(value: i32) -> i32 {
            $inner(value)
        }
    };
}

macro_rules! export_u32_unary {
    ($name:ident, $inner:ident) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(value: u32) -> u32 {
            $inner(value)
        }
    };
}

macro_rules! export_i32_binary {
    ($name:ident, $inner:ident) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(left: i32, right: i32) -> i32 {
            $inner(left, right)
        }
    };
}

macro_rules! export_u32_binary {
    ($name:ident, $inner:ident) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(left: i32, right: i32) -> u32 {
            $inner(left, right)
        }
    };
}

macro_rules! export_i32_to_f64 {
    ($name:ident, $inner:ident) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(value: i32) -> f64 {
            $inner(value)
        }
    };
}

macro_rules! export_f64_to_u32 {
    ($name:ident, $inner:ident) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(value: f64) -> u32 {
            $inner(value) as u32
        }
    };
}

export_u32_unary!(Fix2Frac, fix_to_fract);
export_i32_unary!(Fix2Long, fix_to_long);
export_i32_unary!(Long2Fix, long_to_fix);
export_i32_unary!(Frac2Fix, fract_to_fix);
export_i32_to_f64!(Fix2X, fix_to_float);
export_i32_to_f64!(Frac2X, fract_to_float);
export_i32_to_f64!(Long2X, long_to_float);
export_f64_to_u32!(X2Long, float_to_long);
export_f64_to_u32!(X2Fix, float_to_fix);
export_f64_to_u32!(X2Frac, float_to_fract);
export_i32_binary!(FixDiv, fix_div);
export_i32_binary!(FracDiv, fract_div);
export_i32_binary!(FracMul, fract_mul);
export_u32_binary!(LongHypot, long_hypot);
export_u32_binary!(FixHypot, long_hypot);
export_u32_binary!(FracHypot, long_hypot);

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn ShortMul(left: i16, right: i16) -> i32 {
    short_mul(left, right)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn ShortHypot(left: i16, right: i16) -> u32 {
    short_hypot(left, right)
}

/// C ABI for signed 64-bit multiplication, written as high/low signed words.
///
/// # Safety
/// `result` must point to two writable `i32` words, high word first.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LongMul(left: i32, right: i32, result: *mut i32) {
    let product = long_mul(left, right) as u64;
    unsafe {
        result.write((product >> 32) as i32);
        result.add(1).write(product as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix_ratio_matches_windows_reference_vectors() {
        for (a, b, expected) in [
            (0, 0, 0xffffffff),
            (1, 0, 0xffffffff),
            (-1, 0, 0x80000000),
            (1, 2, 0x00008000),
            (-1, 2, 0xffff8000),
            (32767, 1, 0x7fff0000),
            (-32768, 1, 0x80000000),
            (20000, 3, 0x1a0aaaaa),
            (-20000, 3, 0xe5f55556),
            (16384, 16384, 0x00010000),
        ] {
            assert_eq!(fix_ratio(a, b), expected, "{a} / {b}");
        }
    }

    #[test]
    fn fix_mul_matches_windows_reference_vectors() {
        for (a, b, expected) in [
            (0, 0, 0),
            (65536, 65536, 0x00010000),
            (131072, 32768, 0x00010000),
            (-65536, 65536, -65536),
            (-131072, 32768, -65536),
            (123456, 7890, 0x00003a0f),
            (-123456, 7890, -14863),
            (2147483647, 2147483647, 0x7fff0000),
            (-2147483648, 65536, -2147483648),
        ] {
            assert_eq!(fix_mul(a, b), expected, "{a} * {b}");
        }
    }

    #[test]
    fn fix_round_matches_windows_reference_vectors() {
        for (value, expected) in [
            (0, 0),
            (0x8000, 1),
            (0xffff, 1),
            (0x10000, 1),
            (0x7fff8000, 0x7fff),
            (0x80000000, -32768),
            (0x80008000, -32768),
            (0x80008001, -32768),
            (0xffffffff, -1),
            (0x12348000, 0x1235),
        ] {
            assert_eq!(fix_round(value), expected, "{value:08x}");
        }
    }

    #[test]
    fn fix_sqrt_matches_windows_reference_vectors() {
        for (value, expected) in [
            (0, 0),
            (1, 0x100),
            (2, 0x16a),
            (65536, 0x10000),
            (131072, 0x16a09),
            (262144, 0x20000),
            (92681, 0x1306f),
            (2147483647, 0x00b504f3),
            (-1, 0x00ffffff),
            (-2147483648, 0x00b504f3),
        ] {
            assert_eq!(fix_sqrt(value), expected, "{value}");
        }
    }

    #[test]
    fn pack_bits_matches_windows_reference_vectors() {
        for (input, expected) in [
            (
                &b"AAAABBBCCCDDDDDDDDDEFGHIJK"[..],
                &b"\xfdA\xfeB\xfeC\xf8D\x06EFGHIJK"[..],
            ),
            (&[b'A'; 130][..], &b"\x7fA"[..]),
            (&b"ABCDEFG"[..], &b"\x06ABCDEFG"[..]),
            (&b"A"[..], &b"\x00A"[..]),
        ] {
            let mut output = vec![0_u8; input.len() * 2 + 2];
            let written = pack_bits(input, &mut output);
            assert_eq!(&output[..written], expected);
        }
    }

    #[test]
    fn unpack_bits_matches_reference_round_trips() {
        for input in [
            &b"AAAABBBCCCDDDDDDDDDEFGHIJK"[..],
            &b"ABCDEFG"[..],
            &b"A"[..],
        ] {
            let mut packed = vec![0_u8; input.len() * 2 + 2];
            let packed_len = pack_bits(input, &mut packed);
            let mut decoded = vec![0_u8; input.len()];
            let (consumed, produced) =
                unpack_bits(&packed[..packed_len], &mut decoded, input.len());
            assert_eq!(consumed, packed_len);
            assert_eq!(produced, input.len());
            assert_eq!(decoded, input);
        }
    }

    #[test]
    fn unpack_bits_preserves_the_invalid_long_run_behavior() {
        let mut packed = [0_u8; 262];
        packed[0] = 0x7f;
        packed[1] = b'A';
        let mut decoded = [0_u8; 130];
        let (consumed, produced) = unpack_bits(&packed, &mut decoded, 130);
        assert_eq!(consumed, 133);
        assert_eq!(produced, 130);
        assert_eq!(decoded[0], b'A');
        assert!(decoded[1..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn c_abi_updates_source_and_destination_pointers() {
        let mut source = b"AAAABBBCCCDDDDDDDDDEFGHIJK".to_vec();
        let mut packed = vec![0_u8; 1024];
        let mut source_pointer = source.as_mut_ptr();
        let mut packed_pointer = packed.as_mut_ptr();
        let source_start = source_pointer as usize;
        let packed_start = packed_pointer as usize;
        unsafe {
            PackBits(&mut source_pointer, &mut packed_pointer, 26);
        }
        assert_eq!(source_pointer as usize - source_start, 26);
        let packed_len = packed_pointer as usize - packed_start;
        assert_eq!(packed_len, 16);

        let mut decoded = vec![0_u8; 26];
        let mut packed_read = packed.as_mut_ptr();
        let mut decoded_pointer = decoded.as_mut_ptr();
        let packed_read_start = packed_read as usize;
        let decoded_start = decoded_pointer as usize;
        unsafe {
            UnpackBits(&mut packed_read, &mut decoded_pointer, 26);
        }
        assert_eq!(packed_read as usize - packed_read_start, packed_len);
        assert_eq!(decoded_pointer as usize - decoded_start, 26);
        assert_eq!(decoded, source);
    }

    #[test]
    fn fixed_conversions_match_windows_reference_vectors() {
        for (value, fract, long, fixed, from_fract, fix_float, fract_float, long_float) in [
            (0, 0, 0, 0, 0, 0, 0, 0),
            (
                1,
                0x4000,
                0,
                0x10000,
                0,
                0x3ef0000000000000,
                0x3e10000000000000,
                0x3ff0000000000000,
            ),
            (
                0x8000,
                0x20000000,
                0,
                -2147483648,
                2,
                0x3fe0000000000000,
                0x3f00000000000000,
                0x40e0000000000000,
            ),
            (
                0x10000,
                0x40000000,
                1,
                0,
                4,
                0x3ff0000000000000,
                0x3f10000000000000,
                0x40f0000000000000,
            ),
            (
                0x1ffff,
                0x7fffc000,
                1,
                -65536,
                7,
                0x3ffffff000000000,
                0x3f1ffff000000000,
                0x40fffff000000000,
            ),
            (
                0x20000,
                0,
                2,
                0,
                8,
                0x4000000000000000,
                0x3f20000000000000,
                0x4100000000000000,
            ),
            (
                0x7fffffff,
                0x7fffc000,
                0x7fff,
                -65536,
                0x1ffff,
                0x40dfffffffc00000,
                0x3fffffffffc00000,
                0x41dfffffffc00000,
            ),
            (
                0x80000000,
                0x80000000,
                -32768,
                0,
                -131072,
                0xc0e0000000000000,
                0xc000000000000000,
                0xc1e0000000000000,
            ),
            (
                0xffffffff,
                0xffffc000,
                -1,
                -65536,
                -1,
                0xbef0000000000000,
                0xbe10000000000000,
                0xbff0000000000000,
            ),
        ] {
            assert_eq!(fix_to_fract(value), fract, "Fix2Frac {value:08x}");
            assert_eq!(fix_to_long(value as i32), long, "Fix2Long {value:08x}");
            assert_eq!(long_to_fix(value as i32), fixed, "Long2Fix {value:08x}");
            assert_eq!(
                fract_to_fix(value as i32),
                from_fract,
                "Frac2Fix {value:08x}"
            );
            assert_eq!(
                fix_to_float(value as i32).to_bits(),
                fix_float,
                "Fix2X {value:08x}"
            );
            assert_eq!(
                fract_to_float(value as i32).to_bits(),
                fract_float,
                "Frac2X {value:08x}"
            );
            assert_eq!(
                long_to_float(value as i32).to_bits(),
                long_float,
                "Long2X {value:08x}"
            );
        }
    }

    #[test]
    fn float_conversions_match_windows_reference_vectors() {
        for (bits, long, fixed, fract) in [
            (0x0000000000000000, 0, 0, 0),
            (0x8000000000000000, 0, 0, 0),
            (0x3fe0000000000000, 0, 0x8000, 0x20000000),
            (0x3ff0000000000000, 1, 0x10000, 0x40000000),
            (0x3ff8000000000000, 1, 0x18000, 0x60000000),
            (0x4000000000000000, 2, 0x20000, i32::MAX),
            (0x4004000000000000, 2, 0x28000, i32::MAX),
            (0x4008000000000000, 3, 0x30000, i32::MAX),
            (0xbff8000000000000, -1, -98304, -1610612736),
            (0xc000000000000000, -2, -131072, i32::MIN),
            (0xc004000000000000, -2, -163840, i32::MIN),
            (0xc008000000000000, -3, -196608, i32::MIN),
            (0x41dfffffffc00000, i32::MAX, i32::MAX, i32::MAX),
            (0x41e0000000000000, i32::MAX, i32::MAX, i32::MAX),
            (0x7ff0000000000000, i32::MAX, 0, 0),
            (0xfff0000000000000, i32::MIN, 0, 0),
            (0x7ff8000000000000, i32::MAX, 0, 0),
        ] {
            let value = f64::from_bits(bits);
            assert_eq!(float_to_long(value), long, "X2Long {bits:016x}");
            assert_eq!(float_to_fix(value), fixed, "X2Fix {bits:016x}");
            assert_eq!(float_to_fract(value), fract, "X2Frac {bits:016x}");
        }
    }

    #[test]
    fn division_and_fraction_multiplication_match_reference() {
        for (a, b, fix, fract, product) in [
            (65536, 65536, 0x10000, 0x40000000, 4),
            (-65536, 65536, -65536, -1073741824, -4),
            (65536, -65536, -65536, -1073741824, -4),
            (-65536, -65536, 0x10000, 0x40000000, 4),
            (123456, 7890, 0x000fa5ab, i32::MAX, 0),
            (-123456, 7890, -1025451, i32::MIN, 0),
            (2147483647, 1, i32::MAX, i32::MAX, 1),
            (-2147483648, 1, i32::MIN, i32::MIN, -2),
            (1, 0, i32::MAX, i32::MAX, 0),
            (-1, 0, i32::MIN, i32::MIN, 0),
            (0, 0, i32::MAX, i32::MAX, 0),
        ] {
            assert_eq!(fix_div(a, b), fix, "FixDiv {a} {b}");
            assert_eq!(fract_div(a, b), fract, "FracDiv {a} {b}");
            assert_eq!(fract_mul(a, b), product, "FracMul {a} {b}");
        }
    }

    #[test]
    fn short_and_long_multiplication_match_reference() {
        for (a, b, expected) in [
            (2, 3, 6),
            (-2, 3, -6),
            (32767, 32767, 0x3fff0001),
            (-32768, 32767, -1073709056),
        ] {
            assert_eq!(short_mul(a, b), expected);
        }
        for (a, b, high, low) in [
            (2, 3, 0, 6),
            (-2, 3, -1, -6),
            (2147483647, 2147483647, 0x3fffffff, 1),
            (-2147483648, 65536, -32768, 0),
        ] {
            let product = long_mul(a, b);
            assert_eq!((product >> 32) as i32, high);
            assert_eq!(product as i32, low);
            let mut words = [0_i32; 2];
            unsafe { LongMul(a, b, words.as_mut_ptr()) };
            assert_eq!(words, [high, low]);
        }
    }

    #[test]
    fn hypotenuse_matches_reference() {
        for (a, b, expected) in [
            (0, 0, 0),
            (3, 4, 5),
            (-3, 4, 5),
            (32767, 32767, 0xb503),
            (2147483647, 2147483647, 0xb5041008),
        ] {
            assert_eq!(long_hypot(a, b), expected);
        }
        for (a, b, expected) in [
            (3, 4, 5),
            (-3, 4, 5),
            (32767, 32767, 0xb503),
            (-32768, 32767, 0xb504),
        ] {
            assert_eq!(short_hypot(a, b), expected);
        }
    }
}
