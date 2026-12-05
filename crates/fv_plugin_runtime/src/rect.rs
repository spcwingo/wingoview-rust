//! Portable Mac/Windows rectangle helpers.

/// Classic Mac rectangle layout: top, left, bottom, right.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacRect {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}

/// Win32 `RECT` layout: left, top, right, bottom.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MacRect {
    const fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

/// Set a Mac rectangle from left/top/right/bottom coordinates.
///
/// # Safety
/// A non-null `rect` must point to a writable `MacRect`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PISetRect(
    rect: *mut MacRect,
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
) -> u8 {
    let Some(rect) = (unsafe { rect.as_mut() }) else {
        return 0;
    };
    *rect = MacRect {
        top,
        left,
        bottom,
        right,
    };
    1
}

/// Offset a Mac rectangle by signed horizontal and vertical deltas.
///
/// # Safety
/// A non-null `rect` must point to a writable `MacRect`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PIOffsetRect(rect: *mut MacRect, horizontal: i16, vertical: i16) -> u8 {
    let Some(rect) = (unsafe { rect.as_mut() }) else {
        return 0;
    };
    rect.left = rect.left.wrapping_add(horizontal);
    rect.top = rect.top.wrapping_add(vertical);
    rect.right = rect.right.wrapping_add(horizontal);
    rect.bottom = rect.bottom.wrapping_add(vertical);
    1
}

/// Inset a Mac rectangle by signed horizontal and vertical deltas.
///
/// # Safety
/// A non-null `rect` must point to a writable `MacRect`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PIInsetRect(rect: *mut MacRect, horizontal: i16, vertical: i16) -> u8 {
    let Some(rect) = (unsafe { rect.as_mut() }) else {
        return 0;
    };
    rect.top = rect.top.wrapping_add(vertical);
    rect.bottom = rect.bottom.wrapping_sub(vertical);
    rect.left = rect.left.wrapping_add(horizontal);
    rect.right = rect.right.wrapping_sub(horizontal);
    1
}

/// Return whether a rectangle is empty or null.
///
/// # Safety
/// A non-null `rect` must point to a readable `MacRect`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn EmptyRect(rect: *const MacRect) -> u8 {
    let Some(rect) = (unsafe { rect.as_ref() }) else {
        return 1;
    };
    rect.is_empty() as u8
}

/// Test a packed Mac point (`vertical` low word, `horizontal` high word).
///
/// # Safety
/// `rect` must point to a readable `MacRect`.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PIPtInRect(point: u32, rect: *const MacRect) -> u8 {
    let rect = unsafe { &*rect };
    let horizontal = (point >> 16) as u16 as i16;
    let vertical = point as u16 as i16;
    (rect.left <= horizontal
        && horizontal < rect.right
        && rect.top <= vertical
        && vertical < rect.bottom) as u8
}

/// Convert a Win32 rectangle to a Mac rectangle, truncating to 16-bit fields.
///
/// # Safety
/// `source` and `destination` must be valid for their respective rectangle types.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn WinToMacRect(source: *const WinRect, destination: *mut MacRect) {
    let source = unsafe { &*source };
    let destination = unsafe { &mut *destination };
    *destination = MacRect {
        top: source.top as i16,
        left: source.left as i16,
        bottom: source.bottom as i16,
        right: source.right as i16,
    };
}

/// Convert a Mac rectangle to a Win32 rectangle with sign extension.
///
/// # Safety
/// `source` and `destination` must be valid for their respective rectangle types.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn MacToWinRect(source: *const MacRect, destination: *mut WinRect) {
    let source = unsafe { &*source };
    let destination = unsafe { &mut *destination };
    *destination = WinRect {
        left: source.left as i32,
        top: source.top as i32,
        right: source.right as i32,
        bottom: source.bottom as i32,
    };
}

/// Write the non-empty intersection, or an all-zero rectangle when disjoint.
///
/// # Safety
/// All pointers must reference valid rectangles. `destination` may alias either input.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SectRect(
    first: *const MacRect,
    second: *const MacRect,
    destination: *mut MacRect,
) {
    let first = unsafe { *first };
    let second = unsafe { *second };
    let intersection = MacRect {
        top: first.top.max(second.top),
        left: first.left.max(second.left),
        bottom: first.bottom.min(second.bottom),
        right: first.right.min(second.right),
    };
    let intersection = if intersection.is_empty() {
        MacRect {
            top: 0,
            left: 0,
            bottom: 0,
            right: 0,
        }
    } else {
        intersection
    };
    unsafe { *destination = intersection };
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: MacRect = MacRect {
        top: 10,
        left: 20,
        bottom: 40,
        right: 60,
    };

    #[test]
    fn set_offset_inset_and_null_behavior_match_reference() {
        let mut rect = MacRect {
            top: 99,
            left: 99,
            bottom: 99,
            right: 99,
        };
        assert_eq!(unsafe { PISetRect(&mut rect, 20, 10, 60, 40) }, 1);
        assert_eq!(rect, BASE);
        assert_eq!(unsafe { PISetRect(core::ptr::null_mut(), 1, 2, 3, 4) }, 0);
        assert_eq!(unsafe { PIOffsetRect(&mut rect, -5, 7) }, 1);
        assert_eq!(
            rect,
            MacRect {
                top: 17,
                left: 15,
                bottom: 47,
                right: 55
            }
        );
        assert_eq!(unsafe { PIInsetRect(&mut rect, 5, -7) }, 1);
        assert_eq!(
            rect,
            MacRect {
                top: 10,
                left: 20,
                bottom: 54,
                right: 50
            }
        );
        assert_eq!(unsafe { PIOffsetRect(core::ptr::null_mut(), 1, 1) }, 0);
        assert_eq!(unsafe { PIInsetRect(core::ptr::null_mut(), 1, 1) }, 0);
    }

    #[test]
    fn empty_and_point_boundaries_match_reference() {
        assert_eq!(unsafe { EmptyRect(&BASE) }, 0);
        assert_eq!(unsafe { EmptyRect(core::ptr::null()) }, 1);
        assert_eq!(
            unsafe {
                EmptyRect(&MacRect {
                    top: 10,
                    left: 60,
                    bottom: 40,
                    right: 20,
                })
            },
            1
        );
        assert_eq!(
            unsafe {
                EmptyRect(&MacRect {
                    top: 10,
                    left: 20,
                    bottom: 10,
                    right: 60,
                })
            },
            1
        );
        for (horizontal, vertical, expected) in [
            (30, 20, 1),
            (30, 10, 1),
            (20, 20, 1),
            (60, 20, 0),
            (30, 40, 0),
            (-1, 20, 0),
            (30, -1, 0),
        ] {
            let point = ((horizontal as u16 as u32) << 16) | vertical as u16 as u32;
            assert_eq!(
                unsafe { PIPtInRect(point, &BASE) },
                expected,
                "{horizontal}, {vertical}"
            );
        }
    }

    #[test]
    fn conversions_truncate_and_sign_extend_like_reference() {
        let mut mac = MacRect {
            top: 0,
            left: 0,
            bottom: 0,
            right: 0,
        };
        unsafe {
            WinToMacRect(
                &WinRect {
                    left: 20,
                    top: 10,
                    right: 60,
                    bottom: 40,
                },
                &mut mac,
            );
        }
        assert_eq!(mac, BASE);
        unsafe {
            WinToMacRect(
                &WinRect {
                    left: 65540,
                    top: -65537,
                    right: 131074,
                    bottom: -131075,
                },
                &mut mac,
            );
        }
        assert_eq!(
            mac,
            MacRect {
                top: -1,
                left: 4,
                bottom: -3,
                right: 2
            }
        );

        let mut win = WinRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            MacToWinRect(
                &MacRect {
                    top: -1,
                    left: -2,
                    bottom: -3,
                    right: -4,
                },
                &mut win,
            );
        }
        assert_eq!(
            win,
            WinRect {
                left: -2,
                top: -1,
                right: -4,
                bottom: -3
            }
        );
    }

    #[test]
    fn intersections_empty_and_aliasing_match_reference() {
        let second = MacRect {
            top: 20,
            left: 30,
            bottom: 50,
            right: 70,
        };
        let expected = MacRect {
            top: 20,
            left: 30,
            bottom: 40,
            right: 60,
        };
        let mut output = MacRect {
            top: 99,
            left: 99,
            bottom: 99,
            right: 99,
        };
        unsafe { SectRect(&BASE, &second, &mut output) };
        assert_eq!(output, expected);
        unsafe {
            SectRect(
                &BASE,
                &MacRect {
                    top: 0,
                    left: 0,
                    bottom: 5,
                    right: 5,
                },
                &mut output,
            )
        };
        assert_eq!(
            output,
            MacRect {
                top: 0,
                left: 0,
                bottom: 0,
                right: 0
            }
        );
        unsafe {
            SectRect(
                &BASE,
                &MacRect {
                    top: 10,
                    left: 60,
                    bottom: 40,
                    right: 80,
                },
                &mut output,
            )
        };
        assert_eq!(
            output,
            MacRect {
                top: 0,
                left: 0,
                bottom: 0,
                right: 0
            }
        );
        let mut aliased = BASE;
        unsafe { SectRect(&aliased, &second, &mut aliased) };
        assert_eq!(aliased, expected);
    }
}
