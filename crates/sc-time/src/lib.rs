//! Process-wide monotonic time base.
//!
//! All SYNC CORE modules express time as `MonoNs`: nanoseconds since a single
//! process epoch taken from [`std::time::Instant`] (CLOCK_MONOTONIC on Linux,
//! QueryPerformanceCounter on Windows, mach_absolute_time on macOS). Using one
//! epoch everywhere lets audio sample clocks, network packets and the output
//! scheduler be compared directly.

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
/// OS sleeps overshoot by 50 µs – 2 ms depending on platform and timer
/// resolution, so we sleep coarsely until `spin_margin` before the deadline and
/// then spin (with `spin_loop` hints and yields). Used by the output scheduler.
pub fn sleep_until_precise(deadline: MonoNs, spin_margin: Duration) {
    loop {
        let now = now_ns();
        let remaining = deadline - now;
        if remaining <= 0 {
            return;
        }
        let rem = Duration::from_nanos(remaining as u64);
        if rem > spin_margin {
            std::thread::sleep(rem - spin_margin);
        } else if rem > Duration::from_micros(50) {
            std::thread::yield_now();
        } else {
            std::hint::spin_loop();
        }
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
}
