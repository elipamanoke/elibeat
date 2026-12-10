//! MIDI clock and MTC input decoding.
//!
//! * [`MidiClockDecoder`]: 24-PPQN clock + Start/Continue/Stop/Song Position.
//!   Tempo is a least-squares fit over the last 48 pulse times (rejects the
//!   pulse jitter typical of USB MIDI). The first clock after Start is beat 0
//!   of bar 0 (MIDI 1.0 spec), SPP sets the position in sixteenths.
//! * [`MtcDecoder`]: quarter-frame and full-frame MIDI Time Code → position.
//!   MTC carries *time*, not tempo: it is displayed and can drive
//!   time-based triggers, but it is not a tempo source.

use sc_types::{MonoNs, SourceKind, SourceObservation};
use serde::Serialize;
use std::collections::VecDeque;

#[derive(Debug, Default)]
pub struct MidiClockDecoder {
    pub beats_per_bar: u8,
    pub latency_ns: MonoNs,
    running: bool,
    transport_seen: bool,
    pulse: i64,
    times: VecDeque<(i64, MonoNs)>,
    pub bpm: Option<f64>,
    pub jitter_us: f64,
}

impl MidiClockDecoder {
    pub fn new(beats_per_bar: u8, latency_ms: f64) -> Self {
        Self {
            beats_per_bar: beats_per_bar.max(1),
            latency_ns: (latency_ms * 1e6) as MonoNs,
            ..Default::default()
        }
    }

    pub fn running(&self) -> bool {
        self.running || !self.transport_seen
    }

    fn fit(&mut self) {
        let n = self.times.len();
        if n < 12 {
            return;
        }
        let (x0, t0) = self.times[0];
        let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
        for &(p, t) in &self.times {
            let x = (p - x0) as f64;
            let y = (t - t0) as f64;
            sx += x;
            sy += y;
            sxx += x * x;
            sxy += x * y;
        }
        let nf = n as f64;
        let d = nf * sxx - sx * sx;
        if d <= 0.0 {
            return;
        }
        let slope = (nf * sxy - sx * sy) / d; // ns per pulse
        if slope <= 0.0 {
            return;
        }
        let icpt = (sy - slope * sx) / nf;
        let mut ss = 0.0;
        for &(p, t) in &self.times {
            let r = (t - t0) as f64 - (icpt + slope * (p - x0) as f64);
            ss += r * r;
        }
        self.jitter_us = (ss / nf).sqrt() / 1e3;
        self.bpm = Some(60e9 / (slope * 24.0));
    }

    /// Feed one MIDI message received at `t`. Returns an observation on beats.
    pub fn handle(&mut self, msg: &[u8], t: MonoNs) -> Option<SourceObservation> {
        match *msg.first()? {
            0xfa => {
                self.running = true;
                self.transport_seen = true;
                self.pulse = 0;
                self.times.clear();
            }
            0xfb => {
                self.running = true;
                self.transport_seen = true;
            }
            0xfc => {
                self.running = false;
                self.transport_seen = true;
            }
            0xf2 if msg.len() >= 3 => {
                let six = (msg[1] as i64 & 0x7f) | ((msg[2] as i64 & 0x7f) << 7);
                self.pulse = six * 6;
                self.times.clear();
            }
            0xf8 => {
                let p = self.pulse;
                self.pulse += 1;
                if let Some(&(lp, lt)) = self.times.back()
                    && (p != lp + 1 || t - lt > 500_000_000)
                {
                    self.times.clear();
                }
                self.times.push_back((p, t));
                while self.times.len() > 48 {
                    self.times.pop_front();
                }
                self.fit();
                if p.rem_euclid(24) == 0 && self.running() {
                    let bpm = self.bpm?;
                    // Beat time from the fitted line (less jitter than the raw pulse).
                    let period = 60e9 / bpm / 24.0;
                    let mean_resid = self
                        .times
                        .iter()
                        .map(|&(q, tq)| tq as f64 - (q - p) as f64 * period)
                        .sum::<f64>()
                        / self.times.len() as f64;
                    let beat = p / 24;
                    let bpb = self.beats_per_bar as i64;
                    return Some(SourceObservation {
                        source: SourceKind::MidiClock,
                        channel: 0,
                        observed_at_ns: t,
                        beat_time_ns: mean_resid as MonoNs - self.latency_ns,
                        beat_in_bar: self.transport_seen.then(|| beat.rem_euclid(bpb) as u8),
                        beats_per_bar: self.beats_per_bar,
                        bpm,
                        confidence: if self.jitter_us < 1000.0 { 0.9 } else { 0.6 },
                        playing: true,
                    });
                }
            }
            _ => {}
        }
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Timecode {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    pub frames: u8,
    /// 24, 25, 29.97 (drop) or 30.
    pub fps: f32,
}

impl Timecode {
    pub fn to_seconds(&self) -> f64 {
        let fps = if self.fps > 29.0 && self.fps < 30.0 {
            30.0
        } else {
            self.fps as f64
        };
        self.hours as f64 * 3600.0
            + self.minutes as f64 * 60.0
            + self.seconds as f64
            + self.frames as f64 / fps.max(1.0)
    }
}

#[derive(Debug, Default)]
pub struct MtcDecoder {
    pieces: [u8; 8],
    seen: u8,
    pub last: Option<(Timecode, MonoNs)>,
}

fn rate(code: u8) -> f32 {
    [24.0, 25.0, 29.97, 30.0][(code & 3) as usize]
}

impl MtcDecoder {
    pub fn handle(&mut self, msg: &[u8], t: MonoNs) -> Option<Timecode> {
        if msg.len() == 2 && msg[0] == 0xf1 {
            let idx = (msg[1] >> 4) & 7;
            self.pieces[idx as usize] = msg[1] & 0x0f;
            self.seen |= 1 << idx;
            if idx == 7 && self.seen == 0xff {
                let p = &self.pieces;
                let tc = Timecode {
                    frames: p[0] | (p[1] << 4),
                    seconds: p[2] | (p[3] << 4),
                    minutes: p[4] | (p[5] << 4),
                    hours: p[6] | ((p[7] & 1) << 4),
                    fps: rate(p[7] >> 1),
                };
                self.seen = 0;
                // The full code describes the frame at the start of the 8-message
                // sequence, which spans two frames: report it +2 frames.
                let mut tc2 = tc;
                tc2.frames += 2;
                self.last = Some((tc2, t));
                return Some(tc2);
            }
        } else if msg.len() == 10 && msg[..5] == [0xf0, 0x7f, 0x7f, 0x01, 0x01] {
            let tc = Timecode {
                hours: msg[5] & 0x1f,
                minutes: msg[6],
                seconds: msg[7],
                frames: msg[8],
                fps: rate(msg[5] >> 5),
            };
            self.last = Some((tc, t));
            return Some(tc);
        }
        None
    }
}

/// Live MIDI input via midir; forwards (timestamp, bytes) to a channel.
#[cfg(feature = "midi")]
pub mod live {
    use crossbeam_channel::Sender;
    use midir::{Ignore, MidiInput, MidiInputConnection};
    use sc_types::MonoNs;

    pub fn list_ports() -> Vec<String> {
        let Ok(m) = MidiInput::new("SYNC CORE in") else {
            return Vec::new();
        };
        m.ports()
            .iter()
            .filter_map(|p| m.port_name(p).ok())
            .collect()
    }

    pub fn open(
        port: &str,
        tx: Sender<(MonoNs, Vec<u8>)>,
    ) -> Result<MidiInputConnection<()>, String> {
        let mut m = MidiInput::new("SYNC CORE in").map_err(|e| e.to_string())?;
        m.ignore(Ignore::ActiveSense);
        let want = port.to_lowercase();
        let p = m
            .ports()
            .into_iter()
            .find(|p| {
                m.port_name(p)
                    .map(|n| n.to_lowercase().contains(&want))
                    .unwrap_or(false)
            })
            .ok_or_else(|| format!("MIDI input '{port}' not found"))?;
        m.connect(
            &p,
            "sync-core-in",
            move |_stamp, bytes, _| {
                // midir's own timestamp has a backend-specific epoch; we stamp on arrival.
                let _ = tx.try_send((sc_time::now_ns(), bytes.to_vec()));
            },
            (),
        )
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_clock_tempo_and_phase_with_jitter() {
        let mut d = MidiClockDecoder::new(4, 0.0);
        let bpm = 125.0;
        let pp = 60e9 / bpm / 24.0;
        let t0: MonoNs = 1_000_000_000;
        let mut rng = 99u64;
        d.handle(&[0xfa], t0 - 1_000_000);
        let mut obs = Vec::new();
        for p in 0..24 * 16 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let jitter = (rng % 1_000_000) as MonoNs; // up to 1 ms USB jitter
            if let Some(o) = d.handle(&[0xf8], t0 + (p as f64 * pp) as MonoNs + jitter) {
                obs.push((p / 24, o));
            }
        }
        assert!((d.bpm.unwrap() - bpm).abs() < 0.05, "{:?}", d.bpm);
        for (b, o) in obs.iter().skip(2) {
            let ideal = t0 + (*b as f64 * 24.0 * pp) as MonoNs;
            let err = (o.beat_time_ns - ideal) as f64 / 1e6;
            assert!((0.0..1.0).contains(&err), "beat {b}: {err} ms");
            assert_eq!(o.beat_in_bar, Some((*b % 4) as u8));
        }
    }

    #[test]
    fn song_position_pointer() {
        let mut d = MidiClockDecoder::new(4, 0.0);
        d.handle(&[0xf2, 8, 0], 0); // 8 sixteenths = beat 2
        d.handle(&[0xfb], 0);
        let mut got = None;
        for p in 0..30 {
            if let Some(o) = d.handle(&[0xf8], p * 20_000_000) {
                got = Some(o);
            }
        }
        // Pulse 0 after SPP is beat 2 → beat_in_bar 2; the next beat is at pulse 24 → 3.
        assert_eq!(got.unwrap().beat_in_bar, Some(3));
    }

    #[test]
    fn mtc_quarter_frames_and_full_frame() {
        let mut d = MtcDecoder::default();
        // 01:02:03:04 @ 25 fps: rate code 1 → hours byte = 0b0_01_00001
        let (h, m, s, f) = (1u8, 2u8, 3u8, 4u8);
        let hr = h | (1 << 5);
        let pieces = [
            f & 0xf,
            f >> 4,
            s & 0xf,
            s >> 4,
            m & 0xf,
            m >> 4,
            hr & 0xf,
            hr >> 4,
        ];
        let mut tc = None;
        for (i, p) in pieces.iter().enumerate() {
            tc = d.handle(&[0xf1, ((i as u8) << 4) | p], 0).or(tc);
        }
        let tc = tc.unwrap();
        assert_eq!(
            (tc.hours, tc.minutes, tc.seconds, tc.frames, tc.fps),
            (1, 2, 3, 6, 25.0)
        );
        let full = d
            .handle(&[0xf0, 0x7f, 0x7f, 0x01, 0x01, hr, m, s, f, 0xf7], 0)
            .unwrap();
        assert_eq!(full.frames, 4);
        assert!((full.to_seconds() - 3723.16).abs() < 1e-9);
    }
}
