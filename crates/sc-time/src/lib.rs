//! Process-wide monotonic time base.
//!
//! All SYNC CORE modules express time as `MonoNs`: nanoseconds since a single
//! process epoch taken from [`std::time::Instant`] (CLOCK_MONOTONIC on Linux,
//! QueryPerformanceCounter on Windows, mach_absolute_time on macOS). Using one
//! epoch everywhere lets audio sample clocks, network packets and the output
//! scheduler be compared directly.

pub mod probe;

use sc_types::MonoNs;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static EPOCH: OnceLock<Instant> = OnceLock::new();

fn epoch() -> Instant {
    *EPOCH.get_or_init(Instant::now)
}

/// Current monotonic time in nanoseconds since the process epoch.
#[inline]
pub fn now_ns() -> MonoNs {
    epoch().elapsed().as_nanos() as MonoNs
}

/// Convert an `Instant` into the process time base.
#[inline]
pub fn instant_to_ns(i: Instant) -> MonoNs {
    let e = epoch();
    if i >= e {
        (i - e).as_nanos() as MonoNs
    } else {
        -((e - i).as_nanos() as MonoNs)
    }
}

/// Convert a process time back into an `Instant`.
#[inline]
pub fn ns_to_instant(ns: MonoNs) -> Instant {
    let e = epoch();
    if ns >= 0 {
        e + Duration::from_nanos(ns as u64)
    } else {
        e - Duration::from_nanos((-ns) as u64)
    }
}

pub const NS_PER_SEC: f64 = 1_000_000_000.0;

#[inline]
pub fn ns_to_secs(ns: MonoNs) -> f64 {
    ns as f64 / NS_PER_SEC
}

#[inline]
pub fn secs_to_ns(s: f64) -> MonoNs {
    (s * NS_PER_SEC).round() as MonoNs
}

/// Sleep until `deadline` with sub-millisecond precision.
///
/// OS sleeps overshoot: 50 µs – 2 ms on Linux and Windows (with
/// [`init_timing`]), and on macOS by a *fraction of the requested duration*
/// (timer coalescing), which reaches tens of milliseconds for long sleeps.
/// So we never block in one long piece: each sleep covers at most half of
/// the time left before `spin_margin`, sleeps up to 1 ms are taken
/// whole, and the last `spin_margin` is spent spinning (with `spin_loop`
/// hints and yields). Used by the output scheduler and the simulators.
pub fn sleep_until_precise(deadline: MonoNs, spin_margin: Duration) {
    loop {
        let now = now_ns();
        let remaining = deadline - now;
        if remaining <= 0 {
            return;
        }
        let rem = Duration::from_nanos(remaining as u64);
        if rem > spin_margin {
            std::thread::sleep(sleep_step(rem - spin_margin));
        } else if rem > Duration::from_micros(50) {
            std::thread::yield_now();
        } else {
            std::hint::spin_loop();
        }
    }
}

/// How late a blocking OS wait (channel or condition-variable timeout) may
/// wake on this platform: callers stop blocking this long before a deadline
/// and finish with [`sleep_until_precise`]. Windows waits follow the 1 ms
/// system tick set by [`init_timing`] and can end up to ~2 ms late.
pub const WAIT_SLACK: Duration = if cfg!(windows) {
    Duration::from_micros(2500)
} else if cfg!(target_vendor = "apple") {
    Duration::from_micros(1500)
} else {
    Duration::from_micros(1000)
};

/// How long it is safe to block in one OS wait (sleep, channel or socket
/// timeout) when `left` remains before the moment the caller must be awake.
///
/// Waits are halved down to 1 ms so that a proportional overshoot (macOS
/// timer coalescing: about a quarter of the wait, measured on Apple Silicon)
/// or a coarse timer tick (Windows) is caught by the next, shorter wait; a
/// wait of up to 1 ms is returned unchanged. A 100 ms wait costs ~8 wake-ups.
#[inline]
pub fn sleep_step(left: Duration) -> Duration {
    const WHOLE: Duration = Duration::from_millis(1);
    if left <= WHOLE {
        left
    } else {
        (left / 2).max(WHOLE)
    }
}

/// Prepare the process for precise timing. Idempotent; call once at start.
///
/// * Windows: `timeBeginPeriod(1)` – the system timer runs at 1 ms instead of
///   15.6 ms, so sleeps, condition variables, channel and socket timeouts
///   wake on time (multimedia/audio applications do the same; the period is
///   kept for the lifetime of the process).
/// * Other platforms: nothing to do.
pub fn init_timing() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        #[cfg(windows)]
        // SAFETY: plain Win32 call without pointers; winmm ships with Windows.
        unsafe {
            win::timeBeginPeriod(1);
        }
    });
}

/// Mark the calling thread as timing-critical (output workers, core loop,
/// clock sources). Also calls [`init_timing`].
///
/// * macOS: QoS class *user-interactive*, which exempts the thread's timers
///   from coalescing and gives it the performance cores.
/// * Windows: `THREAD_PRIORITY_HIGHEST` so it is not delayed behind normal
///   threads (UI, analysis) on a busy machine.
/// * Linux: unchanged (real-time scheduling needs privileges; normal
///   priority measured sufficient, see docs/TESTING.md).
pub fn set_timing_thread() {
    init_timing();
    #[cfg(target_vendor = "apple")]
    // SAFETY: affects only the calling thread; arguments are constants.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
    #[cfg(windows)]
    // SAFETY: GetCurrentThread returns a pseudo handle that needs no closing.
    unsafe {
        win::SetThreadPriority(win::GetCurrentThread(), win::THREAD_PRIORITY_HIGHEST);
    }
}

#[cfg(windows)]
#[allow(non_snake_case)]
mod win {
    pub const THREAD_PRIORITY_HIGHEST: i32 = 2;
    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn timeBeginPeriod(period_ms: u32) -> u32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetCurrentThread() -> *mut core::ffi::c_void;
        pub fn SetThreadPriority(thread: *mut core::ffi::c_void, priority: i32) -> i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_and_roundtrip() {
        let a = now_ns();
        let b = now_ns();
        assert!(b >= a);
        let i = ns_to_instant(a);
        assert!((instant_to_ns(i) - a).abs() < 1_000);
    }

    #[test]
    fn precise_sleep_is_precise() {
        // Measured, not assumed: deadline error must be below 300 µs on CI hosts.
        let mut worst = 0i64;
        for _ in 0..20 {
            let deadline = now_ns() + 3_000_000;
            sleep_until_precise(deadline, Duration::from_micros(1500));
            let err = now_ns() - deadline;
            worst = worst.max(err);
        }
        assert!(worst < 300_000, "worst wake-up error {worst} ns");
    }

    #[test]
    fn long_sleep_is_precise() {
        // Long sleeps are where macOS coalescing used to add tens of ms.
        set_timing_thread();
        let mut worst = 0i64;
        for _ in 0..5 {
            let deadline = now_ns() + 120_000_000;
            sleep_until_precise(deadline, Duration::from_micros(1500));
            worst = worst.max(now_ns() - deadline);
        }
        println!("long sleep worst wake-up error {} µs", worst / 1000);
        assert!(worst < 500_000, "worst wake-up error {worst} ns");
    }

    #[test]
    fn sleep_step_halves_long_waits() {
        let ms = Duration::from_millis;
        let us = Duration::from_micros;
        assert_eq!(sleep_step(us(800)), us(800));
        assert_eq!(sleep_step(ms(3)), us(1500));
        assert_eq!(sleep_step(us(1500)), ms(1));
        assert_eq!(sleep_step(ms(100)), ms(50));
    }
}
