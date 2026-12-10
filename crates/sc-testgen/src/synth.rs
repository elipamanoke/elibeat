use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Deterministic xorshift RNG (no external dependency, reproducible everywhere).
#[derive(Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// Uniform in [-1, 1).
    pub fn bipolar(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Rhythm patterns. Each describes one bar of 4 beats in 16th-note steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Kick on every beat, open hat on the off-beats, rumble bass.
    Techno,
    /// Four-on-the-floor kick, clap on 2 & 4, off-beat hats, off-beat bass.
    House,
    /// Like house, 16th rolling bass, supersaw chords, crash every 8 bars.
    Trance,
    /// 2-step DnB: kick on 1 and the "and" of 2-ish, snare on 2 & 4, 16th hats.
    DrumAndBass,
    /// Syncopated breakbeat: kick on 1, 1-a, 3-and; snare 2 & 4.
    Breakbeat,
    /// Half-time feel: kick on 1, snare on 3 only.
    HalfTime,
    /// Only off-beat hats + chords, no kick (a breakdown / intro texture).
    NoKick,
    /// Pads + lead only, no percussion (ambient breakdown).
    Ambient,
    /// Digital silence.
    Silence,
}

/// Layers mixed on top of the rhythm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Layers {
    pub bass: bool,
    pub chords: bool,
    /// Bright, loud synth lead with lots of energy above 2 kHz.
    pub lead: bool,
    /// Crash cymbal on the downbeat of every N-th bar (0 = none).
    pub crash_every_bars: u32,
    /// Background noise level (linear), simulates crowd mic / bad line.
    pub noise: f32,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            bass: true,
            chords: true,
            lead: false,
            crash_every_bars: 8,
            noise: 0.0,
        }
    }
}

/// A run of bars with a common style and a (possibly ramping) tempo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub bars: u32,
    pub style: Style,
    pub bpm_start: f64,
    /// Tempo at the end of the segment (linear ramp in beats); = start for constant.
    pub bpm_end: f64,
    pub layers: Layers,
    /// Section label emitted at the start of the segment, e.g. "break", "drop".
    pub label: Option<String>,
}

impl Segment {
    pub fn new(bars: u32, style: Style, bpm: f64) -> Self {
        Self {
            bars,
            style,
            bpm_start: bpm,
            bpm_end: bpm,
            layers: Layers::default(),
            label: None,
        }
    }
    pub fn ramp(mut self, to_bpm: f64) -> Self {
        self.bpm_end = to_bpm;
        self
    }
    pub fn layers(mut self, l: Layers) -> Self {
        self.layers = l;
        self
    }
    pub fn label(mut self, l: &str) -> Self {
        self.label = Some(l.to_string());
        self
    }
}

/// One ground-truth beat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TruthBeat {
    pub time: f64,
    /// 0-based position in the bar.
    pub beat_in_bar: u8,
    pub bpm: f64,
    /// False inside Silence segments (no musical beat audible).
    pub audible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TruthEvent {
    pub time: f64,
    pub label: String,
}

/// A rendered test track.
pub struct Rendered {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
    pub beats: Vec<TruthBeat>,
    pub events: Vec<TruthEvent>,
}

impl Rendered {
    pub fn duration(&self) -> f64 {
        self.samples.len() as f64 / self.sample_rate as f64
    }
    pub fn downbeats(&self) -> Vec<f64> {
        self.beats
            .iter()
            .filter(|b| b.beat_in_bar == 0 && b.audible)
            .map(|b| b.time)
            .collect()
    }
    pub fn audible_beat_times(&self) -> Vec<f64> {
        self.beats
            .iter()
            .filter(|b| b.audible)
            .map(|b| b.time)
            .collect()
    }
    /// Write a 16-bit mono WAV (for listening / feeding into other tools).
    pub fn write_wav(&self, path: &std::path::Path) -> Result<(), hound::Error> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: self.sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec)?;
        for &s in &self.samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        w.finalize()
    }
    /// Beat annotation in the common "time<TAB>beat-in-bar(1-based)" format.
    pub fn beats_annotation(&self) -> String {
        let mut s = String::new();
        for b in self.beats.iter().filter(|b| b.audible) {
            s.push_str(&format!("{:.6}\t{}\n", b.time, b.beat_in_bar + 1));
        }
        s
    }
}

/// Full track description.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackSpec {
    pub sample_rate: u32,
    /// Silence before the first beat, seconds.
    pub lead_in: f64,
    pub segments: Vec<Segment>,
    pub seed: u64,
    /// Overall gain (lets tests check level independence).
    pub gain: f32,
}

impl TrackSpec {
    pub fn new(sample_rate: u32, segments: Vec<Segment>) -> Self {
        Self {
            sample_rate,
            lead_in: 0.25,
            segments,
            seed: 7,
            gain: 0.5,
        }
    }
}

// ---------------------------------------------------------------------------
// Instruments (one-shots rendered into the mix at sample positions)
// ---------------------------------------------------------------------------

fn add(buf: &mut [f32], at: usize, src: &[f32], gain: f32) {
    if at >= buf.len() {
        return;
    }
    let n = src.len().min(buf.len() - at);
    for i in 0..n {
        buf[at + i] += src[i] * gain;
    }
}

struct Kit {
    kick: Vec<f32>,
    snare: Vec<f32>,
    clap: Vec<f32>,
    hat_closed: Vec<f32>,
    hat_open: Vec<f32>,
    crash: Vec<f32>,
}

/// One-pole high-pass / low-pass helpers for shaping noise.
fn highpass(x: &mut [f32], sr: f32, fc: f32) {
    let rc = 1.0 / (2.0 * PI * fc);
    let a = rc / (rc + 1.0 / sr);
    let (mut py, mut px) = (0.0f32, 0.0f32);
    for s in x.iter_mut() {
        let y = a * (py + *s - px);
        px = *s;
        py = y;
        *s = y;
    }
}
fn lowpass(x: &mut [f32], sr: f32, fc: f32) {
    let a = 1.0 - (-2.0 * PI * fc / sr).exp();
    let mut y = 0.0f32;
    for s in x.iter_mut() {
        y += a * (*s - y);
        *s = y;
    }
}

impl Kit {
    fn new(sr: u32, rng: &mut Rng) -> Self {
        let srf = sr as f32;
        let len = |secs: f32| (secs * srf) as usize;
        // Kick: pitch sweep 160 Hz → 48 Hz, exponential amplitude decay, click.
        let mut kick = vec![0.0; len(0.35)];
        let mut phase = 0.0f32;
        for (i, s) in kick.iter_mut().enumerate() {
            let t = i as f32 / srf;
            let f = 48.0 + 112.0 * (-t * 28.0).exp();
            phase += 2.0 * PI * f / srf;
            let amp = (-t * 9.0).exp();
            let click = if t < 0.002 {
                (1.0 - t / 0.002) * 0.4
            } else {
                0.0
            };
            *s = (phase.sin() * amp + click).tanh();
        }
        // Snare: 190 Hz body + band-limited noise.
        let mut snare_noise: Vec<f32> = (0..len(0.22)).map(|_| rng.bipolar()).collect();
        highpass(&mut snare_noise, srf, 1200.0);
        lowpass(&mut snare_noise, srf, 7000.0);
        let snare: Vec<f32> = snare_noise
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let t = i as f32 / srf;
                let body = (2.0 * PI * 190.0 * t).sin() * (-t * 30.0).exp() * 0.6;
                body + n * (-t * 18.0).exp() * 1.2
            })
            .collect();
        // Clap: three noise bursts 10 ms apart, band-passed around 1–3 kHz.
        let mut clap = vec![0.0f32; len(0.25)];
        for burst in 0..3 {
            let off = len(0.010) * burst;
            for i in 0..len(0.2) {
                if off + i < clap.len() {
                    let t = i as f32 / srf;
                    let dec = if burst < 2 {
                        (-t * 200.0).exp()
                    } else {
                        (-t * 22.0).exp()
                    };
                    clap[off + i] += rng.bipolar() * dec;
                }
            }
        }
        highpass(&mut clap, srf, 900.0);
        lowpass(&mut clap, srf, 3500.0);
        clap.iter_mut().for_each(|s| *s *= 1.6);
        // Hats: high-passed noise.
        let mut hat_closed: Vec<f32> = (0..len(0.05)).map(|_| rng.bipolar()).collect();
        highpass(&mut hat_closed, srf, 7000.0);
        for (i, s) in hat_closed.iter_mut().enumerate() {
            *s *= (-(i as f32 / srf) * 90.0).exp();
        }
        let mut hat_open: Vec<f32> = (0..len(0.22)).map(|_| rng.bipolar()).collect();
        highpass(&mut hat_open, srf, 6000.0);
        for (i, s) in hat_open.iter_mut().enumerate() {
            *s *= (-(i as f32 / srf) * 14.0).exp();
        }
        let mut crash: Vec<f32> = (0..len(1.6)).map(|_| rng.bipolar()).collect();
        highpass(&mut crash, srf, 4000.0);
        for (i, s) in crash.iter_mut().enumerate() {
            *s *= (-(i as f32 / srf) * 2.2).exp() * 0.8;
        }
        Self {
            kick,
            snare,
            clap,
            hat_closed,
            hat_open,
            crash,
        }
    }
}

/// Chord progression (one chord per bar, roots in Hz) — harmonic change on the
/// downbeat is one of the cues real downbeat detectors rely on.
const PROGRESSION: [[f32; 3]; 4] = [
    [220.00, 261.63, 329.63], // Am
    [174.61, 220.00, 261.63], // F
    [261.63, 329.63, 392.00], // C
    [196.00, 246.94, 293.66], // G
];
const BASS_ROOTS: [f32; 4] = [55.0, 43.65, 65.41, 49.0];

/// Per-bar step patterns (16 steps). Returns (kick, snare, clap, hat_closed, hat_open).
fn pattern(style: Style) -> ([u8; 16], [u8; 16], [u8; 16], [u8; 16], [u8; 16]) {
    let s = |idx: &[usize]| {
        let mut p = [0u8; 16];
        for &i in idx {
            p[i] = 1;
        }
        p
    };
    match style {
        Style::Techno => (
            s(&[0, 4, 8, 12]),
            s(&[]),
            s(&[]),
            s(&[0, 4, 8, 12, 14]),
            s(&[2, 6, 10, 14]),
        ),
        Style::House => (
            s(&[0, 4, 8, 12]),
            s(&[]),
            s(&[4, 12]),
            s(&[1, 3, 5, 7, 9, 11, 13, 15]),
            s(&[2, 6, 10, 14]),
        ),
        Style::Trance => (
            s(&[0, 4, 8, 12]),
            s(&[]),
            s(&[4, 12]),
            s(&[0, 1, 3, 4, 5, 7, 8, 9, 11, 12, 13, 15]),
            s(&[2, 6, 10, 14]),
        ),
        Style::DrumAndBass => (
            s(&[0, 10]),
            s(&[4, 12]),
            s(&[]),
            s(&[0, 2, 4, 6, 8, 10, 12, 14]),
            s(&[]),
        ),
        Style::Breakbeat => (
            s(&[0, 3, 10]),
            s(&[4, 12]),
            s(&[]),
            s(&[0, 2, 4, 6, 8, 10, 12, 14]),
            s(&[7]),
        ),
        Style::HalfTime => (
            s(&[0, 3]),
            s(&[8]),
            s(&[]),
            s(&[0, 2, 4, 6, 8, 10, 12, 14]),
            s(&[]),
        ),
        Style::NoKick => (s(&[]), s(&[]), s(&[4, 12]), s(&[]), s(&[2, 6, 10, 14])),
        Style::Ambient | Style::Silence => (s(&[]), s(&[]), s(&[]), s(&[]), s(&[])),
    }
}

/// Render a track. Deterministic for a given spec.
pub fn render(spec: &TrackSpec) -> Rendered {
    let sr = spec.sample_rate;
    let srf = sr as f64;
    let mut rng = Rng::new(spec.seed);
    let kit = Kit::new(sr, &mut rng);

    // Pass 1: compute every 16th-step time by integrating the tempo.
    struct Step {
        time: f64,
        step: usize,
        bar_global: u32,
        bpm: f64,
        seg: usize,
    }
    let mut steps = Vec::new();
    let mut t = spec.lead_in;
    let mut bar_global = 0u32;
    let mut events = Vec::new();
    for (si, seg) in spec.segments.iter().enumerate() {
        if let Some(l) = &seg.label {
            events.push(TruthEvent {
                time: t,
                label: l.clone(),
            });
        }
        let total_beats = (seg.bars * 4) as f64;
        for bar in 0..seg.bars {
            for step in 0..16 {
                let beat_in_seg = (bar * 4) as f64 + step as f64 / 4.0;
                let frac = if total_beats > 0.0 {
                    beat_in_seg / total_beats
                } else {
                    0.0
                };
                let bpm = seg.bpm_start + (seg.bpm_end - seg.bpm_start) * frac;
                steps.push(Step {
                    time: t,
                    step,
                    bar_global,
                    bpm,
                    seg: si,
                });
                t += 60.0 / bpm / 4.0;
            }
            bar_global += 1;
        }
    }
    let end_time = t + 1.0;
    let n = (end_time * srf) as usize;
    let mut out = vec![0.0f32; n];
    let mut beats = Vec::new();

    // Pass 2: drums, bass, crash at step times.
    for (i, st) in steps.iter().enumerate() {
        let seg = &spec.segments[st.seg];
        let pos = (st.time * srf).round() as usize;
        if st.step % 4 == 0 {
            beats.push(TruthBeat {
                time: st.time,
                beat_in_bar: (st.step / 4) as u8,
                bpm: st.bpm,
                audible: seg.style != Style::Silence,
            });
        }
        if seg.style == Style::Silence {
            continue;
        }
        let (k, sn, cl, hc, ho) = pattern(seg.style);
        // Small deterministic humanisation of hats (±1 ms) to avoid a too-perfect signal.
        let jitter = |rng: &mut Rng| ((rng.bipolar() * 0.001) * srf as f32) as isize;
        if k[st.step] == 1 {
            add(&mut out, pos, &kit.kick, 0.95);
        }
        if sn[st.step] == 1 {
            add(&mut out, pos, &kit.snare, 0.55);
        }
        if cl[st.step] == 1 {
            add(&mut out, pos, &kit.clap, 0.55);
        }
        if hc[st.step] == 1 {
            let p = (pos as isize + jitter(&mut rng)).max(0) as usize;
            add(&mut out, p, &kit.hat_closed, 0.25);
        }
        if ho[st.step] == 1 {
            add(&mut out, pos, &kit.hat_open, 0.22);
        }
        let bar_in_seg =
            st.bar_global - spec.segments[..st.seg].iter().map(|s| s.bars).sum::<u32>();
        if st.step == 0
            && seg.layers.crash_every_bars > 0
            && bar_in_seg % seg.layers.crash_every_bars == 0
            && !matches!(seg.style, Style::Ambient)
        {
            add(&mut out, pos, &kit.crash, 0.3);
        }
        // Bass: note length = one 16th step (or until next note).
        if seg.layers.bass && !matches!(seg.style, Style::Ambient | Style::NoKick) {
            let play = match seg.style {
                Style::Techno => matches!(st.step % 4, 2 | 3),
                Style::House => st.step % 4 == 2,
                Style::Trance => st.step % 4 != 0,
                Style::DrumAndBass | Style::Breakbeat | Style::HalfTime => {
                    matches!(st.step, 0 | 6 | 10)
                }
                _ => false,
            };
            if play {
                let next_t = steps.get(i + 1).map(|s| s.time).unwrap_or(st.time + 0.1);
                let dur = ((next_t - st.time) * srf * 0.9) as usize;
                let f = BASS_ROOTS[(st.bar_global % 4) as usize];
                for j in 0..dur {
                    let tt = j as f32 / sr as f32;
                    let env = (1.0 - j as f32 / dur as f32).powf(0.5) * (tt * 400.0).min(1.0);
                    let v = (2.0 * PI * f * tt).sin() + 0.3 * (2.0 * PI * 2.0 * f * tt).sin();
                    if pos + j < n {
                        out[pos + j] += v * env * 0.35;
                    }
                }
            }
        }
    }

    // Pass 3: sustained chords / lead, one chord per bar, soft attack (non-percussive).
    let bar_starts: Vec<(f64, u32, usize)> = steps
        .iter()
        .filter(|s| s.step == 0)
        .map(|s| (s.time, s.bar_global, s.seg))
        .collect();
    for (bi, &(t0, bar, si)) in bar_starts.iter().enumerate() {
        let seg = &spec.segments[si];
        if seg.style == Style::Silence {
            continue;
        }
        let t1 = bar_starts.get(bi + 1).map(|b| b.0).unwrap_or(t0 + 2.0);
        let (s0, s1) = ((t0 * srf) as usize, ((t1 * srf) as usize).min(n));
        let chord = PROGRESSION[(bar % 4) as usize];
        let len = (s1 - s0).max(1) as f32;
        for j in 0..(s1 - s0) {
            let tt = j as f32 / sr as f32;
            // 30 ms attack, gentle release: chords change on the bar line.
            let env = (tt / 0.03).min(1.0) * (1.0 - 0.4 * j as f32 / len);
            let mut v = 0.0;
            if seg.layers.chords || seg.style == Style::Ambient {
                for &f in &chord {
                    // detuned pair → slow beating, like a pad
                    v += (2.0 * PI * f * tt).sin() + (2.0 * PI * f * 1.004 * tt).sin();
                }
                v *= 0.035;
            }
            if seg.layers.lead {
                // Bright saw lead at 2–4 kHz harmonics region, 8th-note gating.
                let f = chord[2] * 4.0;
                let saw = 2.0 * ((f * tt) % 1.0) - 1.0;
                let gate_period = 60.0 / seg.bpm_start as f32 / 2.0;
                let g = if (tt % gate_period) < gate_period * 0.6 {
                    1.0
                } else {
                    0.25
                };
                v += saw * 0.12 * g;
            }
            out[s0 + j] += v * env;
        }
    }

    // Noise floor + gain.
    for (i, s) in out.iter_mut().enumerate() {
        let _ = i;
        *s *= spec.gain;
    }
    let mut noise_rng = Rng::new(spec.seed ^ 0xABCD);
    let noise_levels: Vec<(usize, usize, f32)> = {
        let mut v = Vec::new();
        for st in steps.iter().filter(|s| s.step == 0) {
            let seg = &spec.segments[st.seg];
            if seg.layers.noise > 0.0 {
                let s0 = (st.time * srf) as usize;
                let s1 = (s0 + (60.0 / st.bpm * 4.0 * srf) as usize).min(n);
                v.push((s0, s1, seg.layers.noise));
            }
        }
        v
    };
    for (s0, s1, lvl) in noise_levels {
        for s in &mut out[s0..s1] {
            *s += noise_rng.bipolar() * lvl;
        }
    }
    // Soft limit.
    for s in out.iter_mut() {
        *s = s.tanh();
    }

    Rendered {
        sample_rate: sr,
        samples: out,
        beats,
        events,
    }
}

/// Ready-made scenarios used by the regression suite and `sync-core gen-test-audio`.
pub mod scenarios {
    use super::*;

    pub fn constant(style: Style, bpm: f64, bars: u32) -> TrackSpec {
        TrackSpec::new(44_100, vec![Segment::new(bars, style, bpm)])
    }

    /// 16 bars groove → 8 bars break (no kick) → drop.
    pub fn break_and_drop(bpm: f64) -> TrackSpec {
        TrackSpec::new(
            44_100,
            vec![
                Segment::new(16, Style::House, bpm),
                Segment::new(8, Style::NoKick, bpm).label("break"),
                Segment::new(16, Style::House, bpm).label("drop"),
            ],
        )
    }

    pub fn tempo_ramp(from: f64, to: f64) -> TrackSpec {
        TrackSpec::new(
            44_100,
            vec![
                Segment::new(12, Style::Techno, from),
                Segment::new(16, Style::Techno, from).ramp(to),
                Segment::new(12, Style::Techno, to),
            ],
        )
    }

    pub fn tempo_jump(from: f64, to: f64) -> TrackSpec {
        TrackSpec::new(
            44_100,
            vec![
                Segment::new(20, Style::House, from),
                Segment::new(24, Style::House, to),
            ],
        )
    }

    pub fn silence_gap(bpm: f64) -> TrackSpec {
        TrackSpec::new(
            44_100,
            vec![
                Segment::new(12, Style::Techno, bpm),
                Segment::new(2, Style::Silence, bpm).label("silence"),
                Segment::new(12, Style::Techno, bpm).label("resume"),
            ],
        )
    }

    pub fn loud_lead(bpm: f64) -> TrackSpec {
        let l = Layers {
            lead: true,
            ..Layers::default()
        };
        TrackSpec::new(44_100, vec![Segment::new(24, Style::Techno, bpm).layers(l)])
    }

    pub fn noisy(style: Style, bpm: f64, noise: f32) -> TrackSpec {
        let l = Layers {
            noise,
            ..Layers::default()
        };
        TrackSpec::new(44_100, vec![Segment::new(24, style, bpm).layers(l)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truth_beats_follow_tempo() {
        let r = render(&scenarios::constant(Style::Techno, 120.0, 4));
        assert_eq!(r.beats.len(), 16);
        for w in r.beats.windows(2) {
            assert!((w[1].time - w[0].time - 0.5).abs() < 1e-9);
        }
        assert_eq!(r.downbeats().len(), 4);
        assert!(r.samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn ramp_integrates_tempo() {
        let r = render(&scenarios::tempo_ramp(120.0, 130.0));
        let last = r.beats.last().unwrap();
        assert!((last.bpm - 130.0).abs() < 0.5);
    }

    #[test]
    fn deterministic() {
        let a = render(&scenarios::constant(Style::House, 124.0, 2));
        let b = render(&scenarios::constant(Style::House, 124.0, 2));
        assert_eq!(a.samples, b.samples);
    }
}
