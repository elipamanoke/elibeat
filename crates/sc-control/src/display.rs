//! The screen of the Launch Control 3 and Launch Control XL 3 (DAW mode).
//!
//! Both programmer's reference guides (LC3 v1.1 p.13–14, LCXL3 v1.0 p.13–14)
//! describe the same messages, differing only in the device byte:
//!
//! * configure a display: `F0 00 20 29 02 <dev> 04 <target> <config> F7`
//! * set a text field:    `F0 00 20 29 02 <dev> 06 <target> <field> <text> F7`
//!
//! SYNC CORE uses the stationary display (target 35h), the one shown unless
//! a control briefly brings up its own, with arrangement 2: three lines,
//! title, name and value. Config 7Fh brings the display up with its current
//! contents. Text is ASCII 20h–7Eh; anything else is replaced by a space,
//! since other control codes "may change in the future". The line length is
//! not documented: lines are kept short and the device decides.

use sc_types::{ClockSnapshot, SourceKind, SyncStatus};

/// Stationary display target.
pub const STATIONARY: u8 = 0x35;
/// Arrangement 2 (title, name, value) with bits 6 and 5 set, as the device
/// default: controls may still bring up their own temporary display.
pub const CONFIG_THREE_LINES: u8 = 0x40 | 0x20 | 2;
/// Bring the configured display up with its current contents.
pub const CONFIG_TRIGGER: u8 = 0x7f;

/// SysEx device byte of a profile with a screen.
pub fn device(profile: &str) -> Option<u8> {
    match profile {
        "launch_control_xl3" => Some(0x15),
        "launch_control_3" => Some(0x16),
        _ => None,
    }
}

pub fn configure(dev: u8, target: u8, config: u8) -> Vec<u8> {
    vec![
        0xf0,
        0x00,
        0x20,
        0x29,
        0x02,
        dev,
        0x04,
        target,
        config & 0x7f,
        0xf7,
    ]
}

pub fn set_text(dev: u8, target: u8, field: u8, text: &str) -> Vec<u8> {
    let mut m = vec![
        0xf0,
        0x00,
        0x20,
        0x29,
        0x02,
        dev,
        0x06,
        target,
        field & 0x7f,
    ];
    m.extend(text.chars().map(|c| {
        if (' '..='~').contains(&c) {
            c as u8
        } else {
            b' '
        }
    }));
    m.push(0xf7);
    m
}

/// The three lines SYNC CORE shows: name, tempo and source, bar.beat and
/// sync state.
pub fn clock_lines(s: &ClockSnapshot) -> [String; 3] {
    let source = match s.active_source {
        Some(SourceKind::Audio) => "Audio",
        Some(SourceKind::DjLink) => "DJ Link",
        Some(SourceKind::ShowKontrol) => "ShowKontrol",
        Some(SourceKind::MidiClock) => "MIDI clock",
        Some(SourceKind::Mtc) => "MTC",
        Some(SourceKind::AbletonLink) => "Link",
        Some(SourceKind::Manual) => "Manual",
        None => "-",
    };
    let status = match s.status {
        SyncStatus::Idle => "idle",
        SyncStatus::Acquiring => "acquiring",
        SyncStatus::Locked => "locked",
        SyncStatus::Freewheel => "freewheel",
        SyncStatus::Stopped => "stopped",
    };
    let tempo = if s.bpm > 0.0 {
        format!("{:.1} BPM {source}", s.bpm)
    } else {
        format!("--- BPM {source}")
    };
    let position = if s.bpm > 0.0 {
        format!("{}.{} {status}", s.bar_number + 1, s.beat_in_bar as u32 + 1)
    } else {
        status.to_string()
    };
    ["SYNC CORE".to_string(), tempo, position]
}

/// What is on one controller's screen, so only changed lines are sent.
#[derive(Debug, Clone, Default)]
pub struct Screen {
    shown: Option<[String; 3]>,
}

impl Screen {
    /// Forget what was sent (after a reconnect): everything goes out again.
    pub fn reset(&mut self) {
        self.shown = None;
    }

    /// Messages that bring the screen to `lines`: on the first call the
    /// display is configured, then only changed fields are rewritten, and
    /// the display is brought up again whenever something changed.
    pub fn update(&mut self, dev: u8, lines: &[String; 3], out: &mut Vec<Vec<u8>>) {
        let first = self.shown.is_none();
        if first {
            out.push(configure(dev, STATIONARY, CONFIG_THREE_LINES));
        }
        let mut changed = false;
        for (i, l) in lines.iter().enumerate() {
            if first || self.shown.as_ref().is_some_and(|s| &s[i] != l) {
                out.push(set_text(dev, STATIONARY, i as u8, l));
                changed = true;
            }
        }
        if changed {
            out.push(configure(dev, STATIONARY, CONFIG_TRIGGER));
        }
        self.shown = Some(lines.clone());
    }
}
