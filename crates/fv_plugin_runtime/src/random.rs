//! Random-number and tick-count helpers exported by `Plugin.dll`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::time::Instant;

static C_RAND_STATE: AtomicU32 = AtomicU32::new(1);
static MPSAFE_SEED: AtomicI32 = AtomicI32::new(1);

fn next_c_rand() -> i32 {
    let mut state = C_RAND_STATE.load(Ordering::Relaxed);
    loop {
        let next = state.wrapping_mul(214_013).wrapping_add(2_531_011);
        match C_RAND_STATE.compare_exchange_weak(state, next, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => return ((next >> 16) & 0x7fff) as i32,
            Err(actual) => state = actual,
        }
    }
}

fn next_mpsafe_seed() -> i32 {
    let mut state = MPSAFE_SEED.load(Ordering::Relaxed);
    loop {
        let next = ((state as i64 * 16_807) % 2_147_483_647) as i32;
        match MPSAFE_SEED.compare_exchange_weak(state, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(actual) => state = actual,
        }
    }
}

/// MSVC-compatible `rand()` with the original default seed of one.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn Random() -> i32 {
    next_c_rand()
}

/// Clamp an MPSafe seed to the original accepted range.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn MPSafe_SetRandomSeed(seed: i32) {
    let seed = if !(1..0x7fff_ffff).contains(&seed) {
        1
    } else {
        seed
    };
    MPSAFE_SEED.store(seed, Ordering::Relaxed);
}

/// Generate the original signed 16-bit MPSafe random value.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn MPSafe_Random() -> i16 {
    let next = next_mpsafe_seed();
    (((next - 1) % 0xfffe) - 0x7fff) as i16
}

fn tick_count_from_millis(milliseconds: u64) -> u32 {
    (milliseconds as u32) >> 4
}

/// Return the low 32-bit millisecond tick count shifted right by four.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn TickCount() -> u32 {
    static START: OnceLock<Instant> = OnceLock::new();
    let elapsed = START.get_or_init(Instant::now).elapsed();
    tick_count_from_millis(elapsed.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn c_random_matches_msvc_reference() {
        C_RAND_STATE.store(1, Ordering::Relaxed);
        let actual: Vec<i32> = (0..10).map(|_| Random()).collect();
        assert_eq!(
            actual,
            [
                41, 18467, 6334, 26500, 19169, 15724, 11478, 29358, 26962, 24464
            ]
        );
    }

    #[test]
    fn mpsafe_sequences_and_seed_clamps_match_reference() {
        for (seed, expected) in [
            (1, [-15961, -9059, -4535, 404, -16410]),
            (0, [-15961, -9059, -4535, 404, -16410]),
            (-5, [-15961, -9059, -4535, 404, -16410]),
            (0x7fff_ffff, [-15961, -9059, -4535, 404, -16410]),
            (12345, [-30997, -21630, -15522, 13478, -10089]),
        ] {
            MPSafe_SetRandomSeed(seed);
            let actual: Vec<i16> = (0..5).map(|_| MPSafe_Random()).collect();
            assert_eq!(actual, expected, "seed {seed}");
        }
    }

    #[test]
    fn tick_count_advances_and_wraps_like_get_tick_count() {
        let first = TickCount();
        std::thread::sleep(Duration::from_millis(20));
        let second = TickCount();
        assert!(second >= first);
        assert!(second - first >= 1);
        assert_eq!(tick_count_from_millis(0), 0);
        assert_eq!(tick_count_from_millis(0xffff_ffff), 0x0fff_ffff);
        assert_eq!(tick_count_from_millis(0x1_0000_0000), 0);
    }
}
