//! Continuous clock generators.

use crate::Scheduled;
use sc_output::{MidiMsg, OscArg, OutMsg};
use sc_types::{ClockSnapshot, MonoNs, SyncStatus};

fn time_of(s: &ClockSnapshot, beat: f64) -> MonoNs {
    s.at_ns + ((beat - s.beat_position) * 60e9 / s.bpm) as MonoNs
}

/// 24-PPQN MIDI beat clock with transport.
///
/// On start it sends Song Position Pointer (aligned to the current bar) and
/// `Continue` (or `Start` at bar 0) exactly on a pulse, then pulses predicted
/// from the master clock; a stopped/idle clock sends `Stop`.
#[derive(Debug, Clone)]
pub struct MidiClockGen {
    pub output: String,
    pub lookahead_ns: MonoNs,
    /// Send Start/Stop/SPP (some receivers only want pulses).
    pub transport: bool,
    running: bool,
    last_pulse: Option<i64>,
}

impl MidiClockGen {
    pub fn new(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            lookahead_ns: 40_000_000,
            transport: true,
            running: false,
            last_pulse: None,
        }
    }

    pub fn tick(&mut self, s: &ClockSnapshot, now: MonoNs, out: &mut Vec<Scheduled>) {
        let active = matches!(s.status, SyncStatus::Locked | SyncStatus::Freewheel) && s.bpm > 1.0;
        let put = |out: &mut Vec<Scheduled>, due, m| {
            out.push(Scheduled {
                output: self.output.clone(),
                due_ns: due,
                msg: OutMsg::Midi(m),
                rule_id: "midi_clock".into(),
            })
        };
        if !active {
            if self.running && self.transport {
                put(out, now, MidiMsg::Stop);
            }
            self.running = false;
            self.last_pulse = None;
            return;
        }
        let pos_now = s.beat_position + (now - s.at_ns) as f64 * s.bpm / 60e9;
        let horizon = s.beat_position + (now + self.lookahead_ns - s.at_ns) as f64 * s.bpm / 60e9;
        let mut first = (pos_now * 24.0).ceil() as i64;
        if let Some(l) = self.last_pulse {
            // Clock jumps backwards (snap) must not repeat pulses; forward gaps
            // beyond one beat restart from now.
            first = if l + 1 >= first - 24 {
                (l + 1).max(first)
            } else {
                first
            };
        }
        let last = (horizon * 24.0).floor() as i64;
        if !self.running {
            // Start exactly on the next sixteenth (6 pulses) so SPP is exact.
            first = (first + 5).div_euclid(6) * 6;
            if first > last {
                return;
            }
            // SPP relative to the start of the bar that contains the start pulse.
            let bpb = s.beats_per_bar.max(1) as f64;
            let origin = (s.beat_number - s.beat_in_bar as i64) as f64;
            let start_beat = first as f64 / 24.0;
            let bar_start = start_beat - (start_beat - origin).rem_euclid(bpb);
            let sixteenths = ((start_beat - bar_start) * 4.0).round().max(0.0) as u16;
            let t0 = time_of(s, first as f64 / 24.0);
            if self.transport {
                put(out, t0 - 1_000_000, MidiMsg::SongPosition { sixteenths });
                put(
                    out,
                    t0 - 500_000,
                    if sixteenths == 0 {
                        MidiMsg::Start
                    } else {
                        MidiMsg::Continue
                    },
                );
            }
            self.running = true;
        }
        for p in first..=last {
            put(out, time_of(s, p as f64 / 24.0), MidiMsg::Clock);
            self.last_pulse = Some(p);
        }
    }
}

/// Periodic OSC stream of the clock state, e.g. for custom media servers or
/// monitoring: `/{prefix}/bpm f`, `/{prefix}/beat i i i` (bar, beat, beat number),
/// `/{prefix}/phase f f` (beat phase, bar phase), `/{prefix}/status s`.
#[derive(Debug, Clone)]
pub struct StateStream {
    pub output: String,
    pub prefix: String,
    pub rate_hz: f64,
    last: MonoNs,
}

impl StateStream {
    pub fn new(output: impl Into<String>, prefix: impl Into<String>, rate_hz: f64) -> Self {
        Self {
            output: output.into(),
            prefix: prefix.into(),
            rate_hz,
            last: 0,
        }
    }
    pub fn tick(&mut self, s: &ClockSnapshot, now: MonoNs, out: &mut Vec<Scheduled>) {
        if now - self.last < (1e9 / self.rate_hz.max(0.1)) as MonoNs {
            return;
        }
        self.last = now;
        let p = &self.prefix;
        let mut put = |a: String, args: Vec<OscArg>| {
            out.push(Scheduled {
                output: self.output.clone(),
                due_ns: now,
                msg: OutMsg::Osc { address: a, args },
                rule_id: "state_stream".into(),
            })
        };
        put(format!("{p}/bpm"), vec![OscArg::Float(s.bpm as f32)]);
        put(
            format!("{p}/beat"),
            vec![
                OscArg::Int(s.bar_number as i32 + 1),
                OscArg::Int(s.beat_in_bar as i32 + 1),
                OscArg::Int(s.beat_number as i32),
            ],
        );
        put(
            format!("{p}/phase"),
            vec![
                OscArg::Float(s.beat_phase as f32),
                OscArg::Float(s.bar_phase as f32),
            ],
        );
        put(format!("{p}/confidence"), vec![OscArg::Float(s.confidence)]);
        put(
            format!("{p}/status"),
            vec![OscArg::Str(format!("{:?}", s.status).to_lowercase())],
        );
    }
}

/// Continuous DMX channels: BPM (value = bpm − 50, clamped 0…255), beat
/// phase ramp (255→0 per beat), bar phase ramp, beat-in-bar (1…n) and a beat
/// pulse (255 for `pulse_ms` on each beat). Written at `rate_hz`.
#[derive(Debug, Clone)]
pub struct DmxBeatChannels {
    pub output: String,
    /// First channel (1-based); 5 consecutive channels are used.
    pub start_channel: u16,
    pub rate_hz: f64,
    pub pulse_ms: f64,
    last: MonoNs,
}

impl DmxBeatChannels {
    pub fn new(output: impl Into<String>, start_channel: u16) -> Self {
        Self {
            output: output.into(),
            start_channel,
            rate_hz: 44.0,
            pulse_ms: 60.0,
            last: 0,
        }
    }
    pub fn tick(&mut self, s: &ClockSnapshot, now: MonoNs, out: &mut Vec<Scheduled>) {
        if now - self.last < (1e9 / self.rate_hz.max(1.0)) as MonoNs {
            return;
        }
        self.last = now;
        let active = s.bpm > 1.0 && !matches!(s.status, SyncStatus::Idle | SyncStatus::Stopped);
        let pos = s.beat_position + (now - s.at_ns) as f64 * s.bpm / 60e9;
        let phase = pos.rem_euclid(1.0);
        let bpb = s.beats_per_bar.max(1) as f64;
        let bar_start = (s.beat_number - s.beat_in_bar as i64) as f64;
        let bar_phase = ((pos - bar_start) / bpb).rem_euclid(1.0);
        let bib = ((pos - bar_start).floor().rem_euclid(bpb)) as u8 + 1;
        let pulse = active && phase * 60e3 / s.bpm.max(1.0) < self.pulse_ms;
        let v = if active {
            vec![
                (s.bpm - 50.0).clamp(0.0, 255.0).round() as u8,
                ((1.0 - phase) * 255.0) as u8,
                ((1.0 - bar_phase) * 255.0) as u8,
                bib,
                if pulse { 255 } else { 0 },
            ]
        } else {
            vec![0; 5]
        };
        out.push(Scheduled {
            output: self.output.clone(),
            due_ns: now,
            msg: OutMsg::Dmx {
                channel: self.start_channel,
                values: v,
            },
            rule_id: "dmx_beat".into(),
        });
    }
}
