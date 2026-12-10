//! Wake-up precision report of this machine (`sync-core timing-probe`).
//!
//! For plain OS sleeps and for `sleep_until_precise`: the wake-up error per
//! requested duration, with the thread's default settings and after
//! `set_timing_thread`, plus the longest gap a spinning thread did not run
//! (descheduling by the OS or a hypervisor).
use crate::{now_ns, set_timing_thread, sleep_until_precise};
use std::time::Duration;

fn stats(mut v: Vec<f64>) -> String {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    format!(
        "median {:>8.0} µs  p95 {:>8.0} µs  max {:>8.0} µs",
        v[v.len() / 2],
        v[(v.len() * 95 / 100).min(v.len() - 1)],
        v[v.len() - 1]
    )
}

fn run(label: &str) -> f64 {
    let mut worst_precise = 0f64;
    println!("== {label}");
    for ms in [1u64, 3, 10, 50, 200] {
        let n = if ms >= 50 { 8 } else { 30 };
        let os: Vec<f64> = (0..n)
            .map(|_| {
                let t = now_ns();
                std::thread::sleep(Duration::from_millis(ms));
                (now_ns() - t - (ms * 1_000_000) as i64) as f64 / 1e3
            })
            .collect();
        let precise: Vec<f64> = (0..n)
            .map(|_| {
                let d = now_ns() + (ms * 1_000_000) as i64;
                sleep_until_precise(d, Duration::from_micros(1000));
                (now_ns() - d) as f64 / 1e3
            })
            .collect();
        worst_precise = precise.iter().copied().fold(worst_precise, f64::max);
        println!("  {ms:>4} ms  os sleep: {}", stats(os));
        println!("           precise:  {}", stats(precise));
    }
    // Spin for one second; the largest gap between two clock readings is
    // time the thread did not run although it wanted to.
    let end = now_ns() + 1_000_000_000;
    let (mut last, mut worst, mut gaps) = (now_ns(), 0i64, 0u32);
    while last < end {
        let t = now_ns();
        let g = t - last;
        if g > 500_000 {
            gaps += 1;
        }
        worst = worst.max(g);
        last = t;
    }
    println!(
        "  spinning 1 s: longest gap {:.0} µs, {gaps} gaps > 0.5 ms",
        worst as f64 / 1e3
    );
    worst_precise
}

/// Print the report; returns the worst `sleep_until_precise` error in µs
/// with timing-thread settings (what SYNC CORE's outputs experience).
pub fn report() -> f64 {
    println!(
        "{} {} logical CPUs: {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, |n| n.get())
    );
    run("default thread");
    set_timing_thread();
    let worst = run("after set_timing_thread");
    println!(
        "verdict: {}",
        if worst < 500.0 {
            format!("OK – precise wake-ups within {worst:.0} µs")
        } else if worst < 2000.0 {
            format!(
                "usable – worst precise wake-up {worst:.0} µs; close other apps, disable power saving"
            )
        } else {
            format!(
                "NOT suitable for tight timing – worst precise wake-up {worst:.0} µs (virtual machine or heavy load?)"
            )
        }
    );
    worst
}
