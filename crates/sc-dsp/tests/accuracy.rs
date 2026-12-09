//! Detection-accuracy regression suite on synthetic material with exact ground truth.
//!
//! `cargo test -p sc-dsp --test accuracy -- --nocapture` prints the full report.
//! Thresholds below are the *measured* performance minus a safety margin; a
//! change that degrades detection fails CI.
mod common;
use common::{Report, run};
use sc_dsp::AnalyzerConfig;
use sc_testgen::{Style, TrackSpec, render, scenarios};

struct Expect {
    beat_f: f64,
    phase_mean_ms: f64,
    phase_p95_ms: f64,
    bpm_err: f64,
    downbeat_f: f64,
}
const STRICT: Expect = Expect {
    beat_f: 0.98,
    phase_mean_ms: 3.0,
    phase_p95_ms: 6.0,
    bpm_err: 0.1,
    downbeat_f: 0.95,
};

fn check(r: &Report, e: &Expect) {
    println!("{}", r.line());
    assert!(
        r.beat_f.f >= e.beat_f,
        "{}: beat F {:.3} < {}",
        r.name,
        r.beat_f.f,
        e.beat_f
    );
    assert!(
        r.phase.mean_abs_ms <= e.phase_mean_ms,
        "{}: mean phase error {:.1} ms",
        r.name,
        r.phase.mean_abs_ms
    );
    assert!(
        r.phase.p95_abs_ms <= e.phase_p95_ms,
        "{}: p95 phase error {:.1} ms",
        r.name,
        r.phase.p95_abs_ms
    );
    assert!(
        r.bpm_err_mean <= e.bpm_err,
        "{}: BPM error {:.2}",
        r.name,
        r.bpm_err_mean
    );
    assert!(
        r.downbeat_f.f >= e.downbeat_f,
        "{}: downbeat F {:.3}",
        r.name,
        r.downbeat_f.f
    );
}

fn cfg() -> AnalyzerConfig {
    AnalyzerConfig::default()
}

#[test]
fn constant_tempo_genres() {
    let cases: &[(&str, Style, f64)] = &[
        ("techno 128", Style::Techno, 128.0),
        ("melodic techno 122", Style::Techno, 122.0),
        ("house 124", Style::House, 124.0),
        ("progressive house 126", Style::House, 126.0),
        ("trance 138", Style::Trance, 138.0),
        ("edm 150", Style::House, 150.0),
        ("slow house 98", Style::House, 98.0),
        ("breakbeat 130 (syncopated)", Style::Breakbeat, 130.0),
        ("halftime 140", Style::HalfTime, 140.0),
    ];
    for &(name, style, bpm) in cases {
        let r = run(name, &scenarios::constant(style, bpm, 32), cfg(), 6.0);
        check(&r, &STRICT);
        assert_eq!(
            r.tempo_changes, 1,
            "{name}: tempo must lock once and never jump"
        );
    }
}

#[test]
fn drum_and_bass_174() {
    // DnB's off-beat kick makes the phase harder: slightly relaxed.
    let r = run(
        "dnb 174",
        &scenarios::constant(Style::DrumAndBass, 174.0, 48),
        cfg(),
        6.0,
    );
    check(
        &r,
        &Expect {
            beat_f: 0.93,
            phase_mean_ms: 15.0,
            phase_p95_ms: 8.0,
            bpm_err: 0.1,
            downbeat_f: 0.85,
        },
    );
}

#[test]
fn bass_heavy_mix_and_loud_lead() {
    check(
        &run("loud lead 128", &scenarios::loud_lead(128.0), cfg(), 6.0),
        &STRICT,
    );
    check(
        &run(
            "noisy house 125",
            &scenarios::noisy(Style::House, 125.0, 0.08),
            cfg(),
            6.0,
        ),
        &STRICT,
    );
}

#[test]
fn tempo_ramp_is_followed() {
    let r = run(
        "ramp 120→130",
        &scenarios::tempo_ramp(120.0, 130.0),
        cfg(),
        6.0,
    );
    check(
        &r,
        &Expect {
            beat_f: 0.98,
            phase_mean_ms: 8.0,
            phase_p95_ms: 14.0,
            bpm_err: 0.8,
            downbeat_f: 0.95,
        },
    );
    assert_eq!(
        r.tempo_changes, 1,
        "a gradual ramp must not cause hard tempo switches"
    );
}

#[test]
fn tempo_jump_is_followed() {
    let r = run(
        "jump 124→132",
        &scenarios::tempo_jump(124.0, 132.0),
        cfg(),
        6.0,
    );
    check(
        &r,
        &Expect {
            beat_f: 0.97,
            phase_mean_ms: 12.0,
            phase_p95_ms: 60.0,
            bpm_err: 0.8,
            downbeat_f: 0.9,
        },
    );
    assert_eq!(r.tempo_changes, 2);
    let last = r.beats.last().unwrap().2;
    assert!((last - 132.0).abs() < 0.1, "final tempo {last}");
}

#[test]
fn break_and_drop_detected_and_grid_survives_break() {
    let r = run(
        "break+drop 126",
        &scenarios::break_and_drop(126.0),
        cfg(),
        6.0,
    );
    check(
        &r,
        &Expect {
            beat_f: 0.98,
            phase_mean_ms: 3.0,
            phase_p95_ms: 10.0,
            bpm_err: 0.1,
            downbeat_f: 0.95,
        },
    );
    let bar = 4.0 * 60.0 / 126.0;
    let truth_break = r
        .truth
        .events
        .iter()
        .find(|e| e.label == "break")
        .unwrap()
        .time;
    let truth_drop = r
        .truth
        .events
        .iter()
        .find(|e| e.label == "drop")
        .unwrap()
        .time;
    let brk = r
        .sections
        .iter()
        .find(|s| s.1 == "BreakStart")
        .expect("BreakStart")
        .0;
    let drop = r.sections.iter().find(|s| s.1 == "Drop").expect("Drop").0;
    // Break is declared after one bar without kick (by design); drop within one beat.
    assert!(
        brk > truth_break && brk - truth_break < 1.5 * bar,
        "break at {brk:.2}, truth {truth_break:.2}"
    );
    assert!(
        drop >= truth_drop - 0.05 && drop - truth_drop < bar / 4.0 + 0.1,
        "drop at {drop:.2}, truth {truth_drop:.2}"
    );
}

#[test]
fn silence_is_reported_and_tracking_recovers() {
    let r = run(
        "silence gap 128",
        &scenarios::silence_gap(128.0),
        cfg(),
        6.0,
    );
    check(
        &r,
        &Expect {
            beat_f: 0.97,
            phase_mean_ms: 15.0,
            phase_p95_ms: 8.0,
            bpm_err: 0.1,
            downbeat_f: 0.85,
        },
    );
    let gap = r
        .truth
        .events
        .iter()
        .find(|e| e.label == "silence")
        .unwrap()
        .time;
    let s = r
        .sections
        .iter()
        .find(|s| s.1 == "SilenceStart" && s.0 > gap - 0.1)
        .expect("SilenceStart");
    assert!(s.0 - gap < 0.8, "silence reported {:.2}s late", s.0 - gap);
    assert!(r.sections.iter().any(|s| s.1 == "SilenceEnd" && s.0 > gap));
}

#[test]
fn level_independent() {
    for gain in [0.03f32, 0.9] {
        let mut spec: TrackSpec = scenarios::constant(Style::House, 126.0, 24);
        spec.gain = gain;
        check(
            &run(&format!("house gain {gain}"), &spec, cfg(), 6.0),
            &STRICT,
        );
    }
}

#[test]
fn sample_rate_48k_and_96k() {
    for sr in [48_000u32, 96_000] {
        let mut spec = scenarios::constant(Style::Techno, 132.0, 24);
        spec.sample_rate = sr;
        check(
            &run(&format!("techno 132 @{sr}"), &spec, cfg(), 6.0),
            &STRICT,
        );
    }
}

#[test]
fn time_to_first_lock() {
    let r = run(
        "techno 128 lock",
        &scenarios::constant(Style::Techno, 128.0, 16),
        cfg(),
        0.0,
    );
    let first = r.beats.first().expect("beats").0;
    println!("first beat event at {first:.2}s");
    assert!(first < 5.5, "first lock took {first:.2}s");
}

#[test]
fn analysis_is_much_faster_than_real_time() {
    let t = render(&scenarios::constant(Style::Trance, 138.0, 64));
    let mut a = sc_dsp::Analyzer::new(t.sample_rate, cfg());
    let mut ev = Vec::with_capacity(256);
    let start = std::time::Instant::now();
    for b in t.samples.chunks(256) {
        ev.clear();
        a.process(b, &mut ev);
    }
    let el = start.elapsed().as_secs_f64();
    let rtf = t.duration() / el;
    println!(
        "analysis speed: {rtf:.0}× real time ({:.2}% of one core)",
        100.0 / rtf
    );
    // Budget: ≤ 5% of one core even in unoptimised-ish test builds.
    assert!(rtf > 20.0, "real-time factor {rtf:.1}");
}
