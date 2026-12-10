use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v", rename_all = "snake_case")]
pub enum OscArg {
    Int(i32),
    Float(f32),
    Str(String),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MidiMsg {
    /// Channel 1–16, note/velocity 0–127.
    NoteOn {
        ch: u8,
        note: u8,
        vel: u8,
    },
    NoteOff {
        ch: u8,
        note: u8,
    },
    Cc {
        ch: u8,
        cc: u8,
        val: u8,
    },
    ProgramChange {
        ch: u8,
        program: u8,
    },
    Clock,
    Start,
    Continue,
    Stop,
    /// Song position in MIDI beats (16th notes).
    SongPosition {
        sixteenths: u16,
    },
    Raw {
        bytes: Vec<u8>,
    },
}

impl MidiMsg {
    /// Encode to MIDI wire bytes. Writes into `out` (no allocation when it has capacity).
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        let c = |ch: u8| (ch.clamp(1, 16) - 1) & 0x0f;
        match *self {
            MidiMsg::NoteOn { ch, note, vel } => {
                out.extend_from_slice(&[0x90 | c(ch), note & 0x7f, vel & 0x7f])
            }
            MidiMsg::NoteOff { ch, note } => out.extend_from_slice(&[0x80 | c(ch), note & 0x7f, 0]),
            MidiMsg::Cc { ch, cc, val } => {
                out.extend_from_slice(&[0xb0 | c(ch), cc & 0x7f, val & 0x7f])
            }
            MidiMsg::ProgramChange { ch, program } => {
                out.extend_from_slice(&[0xc0 | c(ch), program & 0x7f])
            }
            MidiMsg::Clock => out.push(0xf8),
            MidiMsg::Start => out.push(0xfa),
            MidiMsg::Continue => out.push(0xfb),
            MidiMsg::Stop => out.push(0xfc),
            MidiMsg::SongPosition { sixteenths } => out.extend_from_slice(&[
                0xf2,
                (sixteenths & 0x7f) as u8,
                ((sixteenths >> 7) & 0x7f) as u8,
            ]),
            MidiMsg::Raw { ref bytes } => out.extend_from_slice(bytes),
        }
    }
}

/// A message for one output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutMsg {
    Osc {
        address: String,
        args: Vec<OscArg>,
    },
    Midi(MidiMsg),
    /// Set DMX channels starting at `channel` (1-based) in the output's universe.
    Dmx {
        channel: u16,
        values: Vec<u8>,
    },
    /// Several runs of channels in the output's universe, applied together
    /// and sent as **one** packet. A frame that spans several fixtures must
    /// arrive whole: sent run by run, a receiver would show the first fixture
    /// already on the new step and the last one still on the old.
    DmxRuns {
        runs: Vec<DmxRun>,
    },
}

/// Values for channels `channel ..` (1-based).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DmxRun {
    pub channel: u16,
    pub values: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midi_bytes() {
        let mut b = Vec::new();
        MidiMsg::NoteOn {
            ch: 10,
            note: 36,
            vel: 127,
        }
        .encode(&mut b);
        assert_eq!(b, [0x99, 36, 127]);
        MidiMsg::SongPosition { sixteenths: 300 }.encode(&mut b);
        assert_eq!(b, [0xf2, (300u16 & 0x7f) as u8, (300u16 >> 7) as u8]);
        MidiMsg::Cc {
            ch: 1,
            cc: 200,
            val: 64,
        }
        .encode(&mut b);
        assert_eq!(b, [0xb0, 200 & 0x7f, 64]);
    }
}
