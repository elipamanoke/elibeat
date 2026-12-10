//! Device profiles: physical layout, documented input messages and LED
//! addressing. Every number here is taken from the vendor documents named on
//! each profile; where a document does not say something, the field says so
//! (`input: None` → learn by pressing, `verified: false` → layout assumption).

use serde::{Deserialize, Serialize};

/// What a physical control sends (as documented, or learned).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MidiIn {
    /// Note on/off. `channel` 0–15; `None` = any channel.
    Note { channel: Option<u8>, note: u8 },
    /// Control change. `channel` 0–15; `None` = any channel.
    Cc { channel: Option<u8>, cc: u8 },
}

impl MidiIn {
    pub fn matches(&self, other: &MidiIn) -> bool {
        match (self, other) {
            (
                MidiIn::Note {
                    channel: a,
                    note: n,
                },
                MidiIn::Note {
                    channel: b,
                    note: m,
                },
            ) => n == m && (a.is_none() || b.is_none() || a == b),
            (MidiIn::Cc { channel: a, cc: n }, MidiIn::Cc { channel: b, cc: m }) => {
                n == m && (a.is_none() || b.is_none() || a == b)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// RGB pad / button.
    Pad,
    /// Button with a single-colour (or no) LED.
    Button,
    Knob,
    /// Endless encoder (relative values).
    Encoder,
    Fader,
}

/// How to address a control's LED.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Led {
    None,
    /// Akai RGB: note-on, channel = behaviour, velocity = palette index.
    AkaiRgb {
        channel: u8,
        note: u8,
    },
    /// Akai single-colour: note-on, velocity 0 = off, 1 = on.
    AkaiSingle {
        channel: u8,
        note: u8,
        color: u32,
    },
    /// Launchpad X programmer mode: LED index for the RGB lighting SysEx.
    LpxRgb {
        index: u8,
    },
    /// Launch Control XL: index for the "Set LEDs" SysEx (red/green 0–3).
    LcxlIndex {
        index: u8,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Control {
    pub id: String,
    pub label: String,
    pub kind: ControlKind,
    /// Position and size in layout units (1 unit ≈ one pad).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Documented message the control sends; `None` → learn it.
    pub input: Option<MidiIn>,
    pub led: Led,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    pub id: &'static str,
    pub name: &'static str,
    /// Substrings of the USB MIDI port name (case-insensitive) used to suggest a port.
    pub port_hints: &'static [&'static str],
    pub source: &'static str,
    /// Notes shown in the UI (what is assumed, what must be learned).
    pub notes: &'static [&'static str],
    pub width: f32,
    pub height: f32,
    pub controls: Vec<Control>,
}

#[allow(clippy::too_many_arguments)]
fn c(
    id: String,
    label: String,
    kind: ControlKind,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    input: Option<MidiIn>,
    led: Led,
) -> Control {
    Control {
        id,
        label,
        kind,
        x,
        y,
        w,
        h,
        input,
        led,
    }
}
fn note(ch: u8, n: u8) -> Option<MidiIn> {
    Some(MidiIn::Note {
        channel: Some(ch),
        note: n,
    })
}
fn cc(ch: u8, n: u8) -> Option<MidiIn> {
    Some(MidiIn::Cc {
        channel: Some(ch),
        cc: n,
    })
}

/// Akai APC mini mk2.
/// Source: "APC mini mk2 – Communication Protocol v1.0" (Akai Professional).
pub fn apc_mini_mk2() -> Profile {
    use ControlKind::*;
    let mut v = Vec::new();
    // Pad matrix p.2: 0x00 bottom-left … 0x3F top-right, row-major.
    for row in 0..8u8 {
        for col in 0..8u8 {
            let n = row * 8 + col;
            v.push(c(
                format!("pad{n}"),
                format!("Pad {}", n + 1),
                Pad,
                col as f32,
                (7 - row) as f32,
                1.0,
                1.0,
                note(0, n),
                Led::AkaiRgb {
                    channel: 6,
                    note: n,
                },
            ));
        }
    }
    // Track buttons 0x64–0x6B (red LED), below the grid.
    for i in 0..8u8 {
        v.push(c(
            format!("track{}", i + 1),
            format!("Track {}", i + 1),
            Button,
            i as f32,
            8.15,
            1.0,
            0.55,
            note(0, 0x64 + i),
            Led::AkaiSingle {
                channel: 0,
                note: 0x64 + i,
                color: 0xff0000,
            },
        ));
    }
    // Scene launch 0x70–0x77 (green LED), right column, scene 1 at the top.
    for i in 0..8u8 {
        v.push(c(
            format!("scene{}", i + 1),
            format!("Scene {}", i + 1),
            Button,
            8.2,
            i as f32 + 0.2,
            0.7,
            0.6,
            note(0, 0x70 + i),
            Led::AkaiSingle {
                channel: 0,
                note: 0x70 + i,
                color: 0x00ff00,
            },
        ));
    }
    v.push(c(
        "shift".into(),
        "Shift".into(),
        Button,
        8.2,
        8.15,
        0.7,
        0.55,
        note(0, 0x7a),
        Led::None,
    ));
    // Faders CC 0x30–0x38 (9 = master).
    for i in 0..9u8 {
        v.push(c(
            format!("fader{}", i + 1),
            if i == 8 {
                "Master".into()
            } else {
                format!("Fader {}", i + 1)
            },
            Fader,
            i as f32 + if i == 8 { 0.2 } else { 0.0 },
            8.9,
            if i == 8 { 0.7 } else { 1.0 },
            2.6,
            cc(0, 0x30 + i),
            Led::None,
        ));
    }
    Profile {
        id: "apc_mini_mk2",
        name: "Akai APC mini mk2",
        port_hints: &["apc mini mk2"],
        source: "APC mini mk2 – Communication Protocol v1.0",
        notes: &[
            "Pads 0x00–0x3F from bottom-left (documented). Scene 1 is drawn at the top (Ableton convention, position not stated in the document).",
            "LEDs: Port 0, channel 6 = solid 100 %; colours from the 128-entry palette.",
        ],
        width: 9.0,
        height: 11.6,
        controls: v,
    }
}

/// Akai APC40 mkII.
/// Source: "Akai APC40 Mk2 Communications Protocol v1.2" (19 Jan 2015).
pub fn apc40_mk2() -> Profile {
    use ControlKind::*;
    let mut v = Vec::new();
    // Clip launch 0x00–0x27 (1–40). The document does not state the grid
    // orientation; drawn row-major from the top-left (verify with "identify").
    for i in 0..40u8 {
        let (row, col) = (i / 8, i % 8);
        v.push(c(
            format!("clip{}", i + 1),
            format!("Clip {}", i + 1),
            Pad,
            col as f32,
            row as f32,
            1.0,
            0.8,
            note(0, i),
            Led::AkaiRgb {
                channel: 0,
                note: i,
            },
        ));
    }
    // Scene launch 0x52–0x56 (RGB).
    for i in 0..5u8 {
        v.push(c(
            format!("scene{}", i + 1),
            format!("Scene {}", i + 1),
            Pad,
            8.2,
            i as f32,
            0.9,
            0.8,
            note(0, 0x52 + i),
            Led::AkaiRgb {
                channel: 0,
                note: 0x52 + i,
            },
        ));
    }
    // Per-track buttons (channel = track 0–7).
    let rows: [(u8, &str, f32, u32); 6] = [
        (0x34, "Clip stop", 5.1, 0xff8000),
        (0x33, "Track select", 5.9, 0xff8000),
        (0x32, "Activator", 6.7, 0xff8000),
        (0x42, "A/B", 7.4, 0xffc000),
        (0x31, "Solo", 8.1, 0x0060ff),
        (0x30, "Rec arm", 8.8, 0xff0000),
    ];
    for (n, name, y, col) in rows {
        for t in 0..8u8 {
            v.push(c(
                format!("n{n:02x}t{}", t + 1),
                format!("{name} {}", t + 1),
                Button,
                t as f32,
                y,
                1.0,
                0.55,
                note(t, n),
                Led::AkaiSingle {
                    channel: t,
                    note: n,
                    color: col,
                },
            ));
        }
    }
    v.push(c(
        "stop_all".into(),
        "Stop all clips".into(),
        Button,
        8.2,
        5.1,
        0.9,
        0.55,
        note(0, 0x51),
        Led::None,
    ));
    v.push(c(
        "master".into(),
        "Master".into(),
        Button,
        8.2,
        5.9,
        0.9,
        0.55,
        note(0, 0x50),
        Led::AkaiSingle {
            channel: 0,
            note: 0x50,
            color: 0xff8000,
        },
    ));
    // Faders CC 7 on channel 0–7, master CC 0x0E, crossfader CC 0x0F.
    for t in 0..8u8 {
        v.push(c(
            format!("fader{}", t + 1),
            format!("Fader {}", t + 1),
            Fader,
            t as f32,
            9.6,
            1.0,
            2.6,
            cc(t, 0x07),
            Led::None,
        ));
    }
    v.push(c(
        "master_fader".into(),
        "Master fader".into(),
        Fader,
        8.2,
        9.6,
        0.9,
        2.6,
        cc(0, 0x0e),
        Led::None,
    ));
    v.push(c(
        "crossfader".into(),
        "Crossfader".into(),
        Fader,
        10.4,
        11.3,
        2.6,
        0.7,
        cc(0, 0x0f),
        Led::None,
    ));
    // Track knobs CC 0x30–0x37 (top row), device knobs CC 0x10–0x17 (right block, 2×4).
    for i in 0..8u8 {
        v.push(c(
            format!("tknob{}", i + 1),
            format!("Track knob {}", i + 1),
            Knob,
            i as f32,
            -1.3,
            1.0,
            1.0,
            cc(0, 0x30 + i),
            Led::None,
        ));
        v.push(c(
            format!("dknob{}", i + 1),
            format!("Device knob {}", i + 1),
            Knob,
            9.6 + (i % 4) as f32,
            1.5 + (i / 4) as f32 * 1.2,
            1.0,
            1.0,
            cc(0, 0x10 + i),
            Led::None,
        ));
    }
    v.push(c(
        "tempo".into(),
        "Tempo knob".into(),
        Encoder,
        12.6,
        -1.3,
        0.8,
        0.8,
        cc(0, 0x0d),
        Led::None,
    ));
    v.push(c(
        "cue".into(),
        "Cue level".into(),
        Encoder,
        8.2,
        8.8,
        0.8,
        0.8,
        cc(0, 0x2f),
        Led::None,
    ));
    // Right-hand buttons (single LEDs where documented).
    let side: [(u8, &str, f32, f32, bool); 17] = [
        (0x5b, "Play", 9.6, -1.3, true),
        (0x5d, "Record", 10.6, -1.3, true),
        (0x66, "Session rec", 11.6, -1.3, true),
        (0x57, "Pan", 9.6, -0.3, true),
        (0x58, "Sends", 10.6, -0.3, true),
        (0x59, "User", 11.6, -0.3, true),
        (0x5a, "Metronome", 12.6, -0.3, true),
        (0x3a, "Device ←", 9.6, 4.0, true),
        (0x3b, "Device →", 10.6, 4.0, true),
        (0x3c, "Bank ←", 11.6, 4.0, true),
        (0x3d, "Bank →", 12.6, 4.0, true),
        (0x3e, "Dev on/off", 9.6, 4.7, true),
        (0x3f, "Dev lock", 10.6, 4.7, true),
        (0x40, "Clip/dev view", 11.6, 4.7, true),
        (0x41, "Detail view", 12.6, 4.7, true),
        (0x63, "Tap tempo", 9.6, 6.0, false),
        (0x62, "Shift", 9.6, 6.7, false),
    ];
    for (n, name, x, y, led) in side {
        v.push(c(
            format!("n{n:02x}"),
            name.into(),
            Button,
            x,
            y,
            0.9,
            0.55,
            note(0, n),
            if led {
                Led::AkaiSingle {
                    channel: 0,
                    note: n,
                    color: 0xff8000,
                }
            } else {
                Led::None
            },
        ));
    }
    for (n, name, x, y) in [
        (0x64u8, "Nudge −", 10.6, 6.0),
        (0x65, "Nudge +", 11.6, 6.0),
        (0x5e, "Up", 11.1, 7.4),
        (0x5f, "Down", 11.1, 8.6),
        (0x61, "Left", 10.1, 8.0),
        (0x60, "Right", 12.1, 8.0),
        (0x67, "Bank lock", 12.6, 6.7),
    ] {
        v.push(c(
            format!("n{n:02x}"),
            name.into(),
            Button,
            x,
            y,
            0.9,
            0.55,
            note(0, n),
            Led::None,
        ));
    }
    Profile {
        id: "apc40_mk2",
        name: "Akai APC40 mkII",
        port_hints: &["apc40 mkii", "apc40 mk2", "apc40"],
        source: "Akai APC40 Mk2 Communications Protocol v1.2",
        notes: &[
            "SYNC CORE sends the Introduction message with mode 0x42 (Alternate Ableton Live: momentary buttons, all LEDs host-controlled).",
            "The document does not state the orientation of clip launch 1–40; drawn from the top-left. Use IDENTIFY to check and FLIP GRID if needed.",
            "Positions of the right-hand controls are approximate (from the LED map drawing).",
        ],
        width: 13.6,
        height: 13.4,
        controls: v,
    }
}

/// Novation Launchpad X in Programmer mode.
/// Source: "Launchpad X Programmer's reference manual" (Novation).
pub fn launchpad_x() -> Profile {
    use ControlKind::*;
    let mut v = Vec::new();
    // Grid notes 11–88: row 1 at the bottom (p.10).
    for r in 1..=8u8 {
        for col in 1..=8u8 {
            let n = r * 10 + col;
            v.push(c(
                format!("pad{n}"),
                format!("Pad {n}"),
                Pad,
                (col - 1) as f32,
                (9 - r) as f32,
                1.0,
                1.0,
                note(0, n),
                Led::LpxRgb { index: n },
            ));
        }
        // Right column CC 19 … 89.
        let n = r * 10 + 9;
        v.push(c(
            format!("cc{n}"),
            format!("Side {r}"),
            Pad,
            8.0,
            (9 - r) as f32,
            1.0,
            1.0,
            cc(0, n),
            Led::LpxRgb { index: n },
        ));
    }
    // Top row CC 91–98, logo 99.
    for col in 1..=8u8 {
        let n = 90 + col;
        v.push(c(
            format!("cc{n}"),
            format!("Top {col}"),
            Pad,
            (col - 1) as f32,
            0.0,
            1.0,
            1.0,
            cc(0, n),
            Led::LpxRgb { index: n },
        ));
    }
    v.push(c(
        "logo".into(),
        "Logo".into(),
        Button,
        8.0,
        0.0,
        1.0,
        1.0,
        None,
        Led::LpxRgb { index: 99 },
    ));
    Profile {
        id: "launchpad_x",
        name: "Novation Launchpad X",
        port_hints: &["lpx midi", "launchpad x"],
        source: "Launchpad X Programmer's reference manual",
        notes: &[
            "Use the second USB interface (\"LPX MIDI\", on Windows the second Launchpad X port). SYNC CORE switches it to Programmer mode on connect and back to Live mode on disconnect.",
            "LED colours are sent as exact RGB with the LED lighting SysEx (type 3).",
        ],
        width: 9.0,
        height: 9.0,
        controls: v,
    }
}

/// Novation Launch Control XL (mk1/mk2 protocol).
/// Source: "Launch Control XL Programmer's Reference" (Novation).
pub fn launch_control_xl() -> Profile {
    use ControlKind::*;
    let mut v = Vec::new();
    // The reference does not list the factory template's note/CC numbers:
    // every control is learned. LED indices are documented (p.6).
    for row in 0..3u8 {
        for i in 0..8u8 {
            let idx = row * 8 + i;
            v.push(c(
                format!("knob{}", idx + 1),
                format!(
                    "Knob {}·{}",
                    ["Send A", "Send B", "Pan"][row as usize],
                    i + 1
                ),
                Knob,
                i as f32,
                row as f32,
                1.0,
                1.0,
                None,
                Led::LcxlIndex { index: idx },
            ));
        }
    }
    for i in 0..8u8 {
        v.push(c(
            format!("fader{}", i + 1),
            format!("Fader {}", i + 1),
            Fader,
            i as f32,
            3.1,
            1.0,
            2.6,
            None,
            Led::None,
        ));
        v.push(c(
            format!("focus{}", i + 1),
            format!("Track focus {}", i + 1),
            Pad,
            i as f32,
            5.9,
            1.0,
            0.6,
            None,
            Led::LcxlIndex { index: 24 + i },
        ));
        v.push(c(
            format!("control{}", i + 1),
            format!("Track control {}", i + 1),
            Pad,
            i as f32,
            6.6,
            1.0,
            0.6,
            None,
            Led::LcxlIndex { index: 32 + i },
        ));
    }
    for (i, name) in ["Device", "Mute", "Solo", "Record arm"].iter().enumerate() {
        v.push(c(
            format!("side{}", i + 1),
            (*name).into(),
            Button,
            8.2,
            3.1 + i as f32 * 0.7,
            0.9,
            0.55,
            None,
            Led::LcxlIndex {
                index: 40 + i as u8,
            },
        ));
    }
    for (i, name) in ["Up", "Down", "Left", "Right"].iter().enumerate() {
        v.push(c(
            format!("nav{}", i + 1),
            (*name).into(),
            Button,
            8.2,
            i as f32 * 0.7,
            0.9,
            0.55,
            None,
            Led::LcxlIndex {
                index: 44 + i as u8,
            },
        ));
    }
    Profile {
        id: "launch_control_xl",
        name: "Novation Launch Control XL",
        port_hints: &["launch control xl"],
        source: "Launch Control XL Programmer's Reference",
        notes: &[
            "The reference does not list the factory template's note/CC numbers: press LEARN and touch each control once.",
            "LEDs are set with the 'Set LEDs' SysEx for the chosen template (red/green, 4 levels each; amber/yellow by mixing). Launch Control XL 3 uses a different protocol and is not covered.",
        ],
        width: 9.1,
        height: 7.3,
        controls: v,
    }
}

/// All built-in profiles plus a generic one (learn everything, no LEDs).
pub fn all() -> Vec<Profile> {
    vec![
        apc40_mk2(),
        apc_mini_mk2(),
        launchpad_x(),
        launch_control_xl(),
        generic(),
    ]
}

pub fn generic() -> Profile {
    let mut v = Vec::new();
    for i in 0..32u8 {
        v.push(c(
            format!("b{}", i + 1),
            format!("Button {}", i + 1),
            ControlKind::Button,
            (i % 8) as f32,
            (i / 8) as f32,
            1.0,
            1.0,
            None,
            Led::None,
        ));
    }
    for i in 0..8u8 {
        v.push(c(
            format!("f{}", i + 1),
            format!("Fader/knob {}", i + 1),
            ControlKind::Fader,
            i as f32,
            4.2,
            1.0,
            2.4,
            None,
            Led::None,
        ));
    }
    Profile {
        id: "generic",
        name: "Generic MIDI controller",
        port_hints: &[],
        source: "–",
        notes: &["Any MIDI controller: learn each control; no LED feedback."],
        width: 8.0,
        height: 6.6,
        controls: v,
    }
}

pub fn by_id(id: &str) -> Option<Profile> {
    all().into_iter().find(|p| p.id == id)
}
