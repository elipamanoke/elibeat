#![allow(dead_code)]
use sc_dsp::{AnalysisEventKind, Analyzer, AnalyzerConfig};
use sc_testgen::eval::{DEFAULT_TOLERANCE_S, FMeasure, PhaseStats, f_measure, phase_stats, window};
use sc_testgen::{Rendered, TrackSpec, render};

pub struct Report {
    pub name: String,
    pub beat_f: FMeasure,
    pub phase: PhaseStats,
    pub bpm_err_mean: f64,
    pub downbeat_f: FMeasure,
    pub beats: Vec<(f64, u8, f64)>,
    pub sections: Vec<(f64, String)>,
    pub tempo_changes: usize,
    pub kick_f: FMeasure,
    pub truth: Rendered,
}

/// Run the analyser block-wise (512-sample blocks, like an audio callback) and
/// evaluate beats after `skip_s` seconds of acquisition time.
pub fn run(name: &str, spec: &TrackSpec, cfg: AnalyzerConfig, skip_s: f64) -> Report {
    let truth = render(spec);
    let sr = truth.sample_rate as f64;
    let mut a = Analyzer::new(truth.sample_rate, cfg);
    let mut ev = Vec::with_capacity(256);
    let mut beats = Vec::new();
    let mut kicks = Vec::new();
    let mut sections = Vec::new();
    let mut tempo_changes = 0;
    for block in truth.samples.chunks(512) {
        ev.clear();
        a.process(block, &mut ev);
        for e in &ev {
            let t = e.sample_pos / sr;
            match &e.kind {
                AnalysisEventKind::Beat {
                    beat_in_bar, bpm, ..
                } => beats.push((t, *beat_in_bar, *bpm)),
                AnalysisEventKind::Onset {
                    kind: sc_types::OnsetKind::Kick,
                    ..
                } => kicks.push(t),
                AnalysisEventKind::Section(s) => sections.push((t, format!("{s:?}"))),
                AnalysisEventKind::TempoChanged { .. } => tempo_changes += 1,
                _ => {}
            }
        }
    }
    let end = truth.duration() - 1.5;
    let ref_beats = window(&truth.audible_beat_times(), skip_s, end);
    let est: Vec<f64> = window(&beats.iter().map(|b| b.0).collect::<Vec<_>>(), skip_s, end);
    let beat_f = f_measure(&ref_beats, &est, DEFAULT_TOLERANCE_S);
    let phase = phase_stats(&ref_beats, &est);
    // BPM error vs. the truth tempo at each estimated beat.
    let mut bpm_err = 0.0;
    let mut n = 0;
    for &(t, _, bpm) in beats.iter().filter(|b| b.0 >= skip_s && b.0 < end) {
        let idx = truth
            .beats
            .partition_point(|b| b.time < t)
            .min(truth.beats.len() - 1);
        bpm_err += (bpm - truth.beats[idx].bpm).abs();
        n += 1;
    }
    let ref_down = window(&truth.downbeats(), skip_s + 8.0, end);
    let est_down = window(
        &beats
            .iter()
            .filter(|b| b.1 == 0)
            .map(|b| b.0)
            .collect::<Vec<_>>(),
        skip_s + 8.0,
        end,
    );
    let downbeat_f = f_measure(&ref_down, &est_down, DEFAULT_TOLERANCE_S);
    let kick_f = f_measure(
        &window(&truth.audible_beat_times(), 2.0, end),
        &window(&kicks, 2.0, end),
        0.03,
    );
    Report {
        name: name.to_string(),
        beat_f,
        phase,
        bpm_err_mean: if n > 0 { bpm_err / n as f64 } else { f64::NAN },
        downbeat_f,
        beats,
        sections,
        tempo_changes,
        kick_f,
        truth,
    }
}

impl Report {
    pub fn line(&self) -> String {
        format!(
            "{:<28} beatF={:.3} (P={:.2} R={:.2}) phase mean={:5.1}ms p95={:5.1}ms signed={:+5.1}ms | bpmErr={:.2} | downF={:.3} | kickF={:.3} | tempoChg={} | sections={:?}",
            self.name,
            self.beat_f.f,
            self.beat_f.precision,
            self.beat_f.recall,
            self.phase.mean_abs_ms,
            self.phase.p95_abs_ms,
            self.phase.mean_signed_ms,
            self.bpm_err_mean,
            self.downbeat_f.f,
            self.kick_f.f,
            self.tempo_changes,
            self.sections
                .iter()
                .map(|(t, s)| format!("{s}@{t:.1}"))
                .collect::<Vec<_>>()
        )
    }
}
