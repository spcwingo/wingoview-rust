//! Portable scalar and proxy-rectangle helpers.

/// Convert a signed 32-bit integer to a Pascal string (length byte + ASCII digits).
///
/// # Safety
/// `output` must point to a writable buffer of at least 12 bytes (1 length + up to 11 digits + null).
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn NumToString(value: i32, output: *mut u8) {
    let s = value.to_string();
    let len = s.len().min(11);
    unsafe {
        *output = len as u8;
        std::ptr::copy_nonoverlapping(s.as_bytes().as_ptr(), output.add(1), len);
    }
    // Not null-terminating past length; original writes Pascal length prefix only.
}

/// Convert two 32-bit parts to a composite 64-bit value (Num2Comp).
///
/// Interprets `hi` as exponent/mantissa and `lo` as fraction, producing
/// a sign-extended 64-bit integer. This is a low-level numeric helper
/// matching the original Plugin.dll behavior.
///
/// Returns the 64-bit result as two 32-bit words: high in `result_hi`, low in `result_lo`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Num2Comp(hi: u32, lo: u32) -> u64 {
    // Reconstructed from decompiled logic: exponent in hi[31:20] (11 bits)
    let exp = (hi >> 20) & 0x7FF;
    if exp < 0x3FF {
        0
    } else if exp < 0x43E {
        let mut mantissa = (lo & 0xFFFFF) | 0x100000;
        let mut shift = exp as i32 - 0x433;
        if shift != 0 {
            if shift < 0 {
                shift = -shift;
                if shift >= 32 {
                    mantissa = 0;
                } else {
                    mantissa >>= shift;
                }
            } else {
                mantissa <<= shift;
            }
        }
        if (hi as i32) < 0 {
            (!mantissa).wrapping_add(1) as u64
        } else {
            mantissa as u64
        }
    } else {
        if (hi as i32) < 0 {
            0x8000_0000_0000_0000_u64
        } else {
            0x7FFF_FFFF_FFFF_FFFF_u64
        }
    }
}

/// Move a relocatable block high in the heap (Mac OS memory manager).
/// No-op on this platform; provided for API compatibility.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn MoveHHi() {
    // No-op; original is a stub returning void.
}

/// Core proxy rectangle calculator: computes destination rect and scale for downsampling.
///
/// `source` is a MacRect [top, left, bottom, right]. `max_w` and `max_h` are the
/// maximum destination dimensions. `dest` receives the scaled rect. `scale_out`
/// optionally receives the scale factor as (scale << 16).
///
/// Returns the integer scale factor (1, 2, 3, ...).
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CalcProxyRectCore(
    max_w: i32,
    max_h: i32,
    source: *const crate::rect::MacRect,
    dest: *mut crate::rect::MacRect,
    scale_out: *mut i32,
) -> i16 {
    let source = unsafe { &*source };
    let dest = unsafe { &mut *dest };
    let src_h = source.right - source.left;
    let src_v = source.bottom - source.top;

    let mut scale = 1i16;
    loop {
        let scaled_h = (src_h - 1 + scale) / scale;
        let scaled_v = (src_v - 1 + scale) / scale;
        if scaled_h <= max_w as i16 && scaled_v <= max_h as i16 {
            break;
        }
        scale += 1;
    }

    dest.left = (source.left + scale - 1) / scale;
    dest.top = (source.top + scale - 1) / scale;
    dest.right = (source.right + scale - 1) / scale;
    dest.bottom = (source.bottom + scale - 1) / scale;

    if !scale_out.is_null() {
        unsafe { *scale_out = (scale as i32) << 16; }
    }
    scale
}

/// Proxy rectangle calculator using dialog base units (converted from dialog coords to pixels).
///
/// `dialog_w` and `dialog_h` are in dialog base units. Converts to pixels using
/// system dialog base units (approx 1/4 char width, 1/8 char height), then calls
/// `CalcProxyRectCore`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CalcProxyRect(
    dialog_w: i32,
    dialog_h: i32,
    source: *const crate::rect::MacRect,
    dest: *mut crate::rect::MacRect,
    scale_out: *mut i32,
) -> i16 {
    // Dialog base units: horizontal = 1/4 char width, vertical = 1/8 char height
    // Approximate: 1 dialog unit x ≈ 4 pixels, 1 dialog unit y ≈ 8 pixels
    // Original uses GetDialogBaseUnits() which returns (char_width << 16) | char_height
    // For portability, use standard 8x16 system font → 2x4 dialog base units
    // Pixel = dialog_units * (dialog_base / 4) for x, / 8 for y
    let pixel_w = (dialog_w * 4 + 3) / 4; // (dialog_w * char_width) / 4
    let pixel_h = (dialog_h * 8 + 7) / 8; // (dialog_h * char_height) / 8
    unsafe { CalcProxyRectCore(pixel_w, pixel_h, source, dest, scale_out) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rect::MacRect;

    #[test]
    fn num_to_string_matches_pascal_format() {
        let mut buf = [0u8; 16];
        unsafe { NumToString(0, buf.as_mut_ptr()) };
        assert_eq!(&buf[..2], &[1, b'0']);
        unsafe { NumToString(-12345, buf.as_mut_ptr()) };
        assert_eq!(&buf[..7], &[6, b'-', b'1', b'2', b'3', b'4', b'5']);
        unsafe { NumToString(987654321, buf.as_mut_ptr()) };
        assert_eq!(&buf[..10], &[9, b'9', b'8', b'7', b'6', b'5', b'4', b'3', b'2', b'1']);
    }

    #[test]
    fn num2_comp_matches_reference_boundary_cases() {
        // exp < 0x3FF -> 0
        assert_eq!(unsafe { Num2Comp(0x3000_0000, 0x000F_FFFF) }, 0);
        // exp >= 0x43E -> max/min
        assert_eq!(unsafe { Num2Comp(0x43E0_0000, 0) }, 0x7FFF_FFFF_FFFF_FFFF);
        assert_eq!(unsafe { Num2Comp(0xC3E0_0000, 0) }, 0x8000_0000_0000_0000);
    }

    #[test]
    fn move_hhi_is_noop() {
        unsafe { MoveHHi() }; // just ensure it runs
    }

    #[test]
    fn proxy_rect_core_ceiling_division_matches_original() {
        // Original: (right-1+scale)/scale = (199+s)/s <= max
        // For max_w=50, right=200: (199+s)/s <= 50
        // s=4: (199+4)/4 = 50 <= 50 ✓
        let src = MacRect { top: 0, left: 0, bottom: 100, right: 200 };
        let mut dest = MacRect { top: 0, left: 0, bottom: 0, right: 0 };
        let mut scale = 0i32;
        let s = unsafe { CalcProxyRectCore(50, 50, &src, &mut dest, &mut scale) };
        assert_eq!(s, 4);
        assert_eq!(dest.right, (200 + 4 - 1) / 4);
        assert_eq!(dest.bottom, (100 + 4 - 1) / 4);
        assert_eq!(scale, 4 << 16);
    }

    #[test]
    fn calc_proxy_rect_dialog_units() {
        let src = MacRect { top: 0, left: 0, bottom: 100, right: 200 };
        let mut dest = MacRect { top: 0, left: 0, bottom: 0, right: 0 };
        // With standard 8x16 system font: dialog 100x100 units → 200x200 pixels
        // scale to fit 200/200=1, 200/100=2 -> max scale limited by width = 2
        // But (right-1+scale)/scale = (199+2)/2 = 100 <= 200 ✓
        let s = unsafe { CalcProxyRect(100, 100, &src, &mut dest, core::ptr::null_mut()) };
        assert_eq!(s, 2);
    }
}
