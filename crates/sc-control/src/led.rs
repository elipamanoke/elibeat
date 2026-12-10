//! LED messages per device (formats from the vendor documents, see profiles).

use crate::palette::AKAI_PALETTE;
use crate::profiles::Led;

/// 0xRRGGBB.
pub type Rgb = u32;

fn split(c: Rgb) -> (i32, i32, i32) {
    (
        ((c >> 16) & 255) as i32,
        ((c >> 8) & 255) as i32,
        (c & 255) as i32,
    )
}

/// Scale a colour's brightness (0…1).
pub fn dim(c: Rgb, f: f32) -> Rgb {
    let (r, g, b) = split(c);
    let s = |v: i32| ((v as f32 * f.clamp(0.0, 1.0)).round() as u32).min(255);
    (s(r) << 16) | (s(g) << 8) | s(b)
}

/// Nearest Akai palette index (squared RGB distance; 0 = black).
pub fn akai_index(c: Rgb) -> u8 {
    let (r, g, b) = split(c);
    let mut best = (i32::MAX, 0u8);
    for (i, &p) in AKAI_PALETTE.iter().enumerate() {
        let (pr, pg, pb) = split(p);
        let d = (r - pr).pow(2) + (g - pg).pow(2) + (b - pb).pow(2);
        if d < best.0 {
            best = (d, i as u8);
        }
    }
    best.1
}

/// Launch Control XL velocity byte: red/green 0–3 each, Copy+Clear flags
/// set (Flags = 12, "normal use"). Velocity = 16·green + red + 12.
pub fn lcxl_value(c: Rgb) -> u8 {
    let (r, g, b) = split(c);
    // Blue has no element; fold it into brightness so blue-ish colours are not black.
    let r = r.max(b / 3);
    let g = g.max(b / 3);
    let q = |v: i32| -> u8 {
        match v {
            0..=40 => 0,
            41..=110 => 1,
            111..=190 => 2,
            _ => 3,
        }
    };
    16 * q(g) + q(r) + 12
}

/// Messages that set one LED to `c` (black = off). `lcxl_template` selects
/// the Launch Control XL template (0–15).
pub fn encode(led: &Led, c: Rgb, lcxl_template: u8, out: &mut Vec<Vec<u8>>) {
    match *led {
        Led::None => {}
        Led::AkaiRgb { channel, note } => {
            out.push(vec![0x90 | (channel & 15), note & 0x7f, akai_index(c)]);
        }
        Led::AkaiSingle { channel, note, .. } => {
            // Single LEDs: 0 = off, 1 = on (blink is done by SYNC CORE).
            let on = split(c) != (0, 0, 0) && {
                let (r, g, b) = split(c);
                r.max(g).max(b) > 60
            };
            out.push(vec![0x90 | (channel & 15), note & 0x7f, on as u8]);
        }
        Led::LpxRgb { index } => {
            let (r, g, b) = split(c);
            // F0 00 20 29 02 0C 03 <type 3 = RGB> <index> <r> <g> <b> F7, components 0–127.
            out.push(vec![
                0xf0,
                0x00,
                0x20,
                0x29,
                0x02,
                0x0c,
                0x03,
                0x03,
                index,
                (r >> 1) as u8,
                (g >> 1) as u8,
                (b >> 1) as u8,
                0xf7,
            ]);
        }
        Led::Lcxl3Rgb { index } | Led::Lc3Rgb { index } => {
            let (r, g, b) = split(c);
            // F0 00 20 29 02 <device> 01 53 <control index> <R> <G> <B> F7
            // (both programmer's guides, p.12): device 15h XL 3, 16h LC3.
            let device = if matches!(led, Led::Lc3Rgb { .. }) {
                0x16
            } else {
                0x15
            };
            out.push(vec![
                0xf0,
                0x00,
                0x20,
                0x29,
                0x02,
                device,
                0x01,
                0x53,
                index,
                (r >> 1) as u8,
                (g >> 1) as u8,
                (b >> 1) as u8,
                0xf7,
            ]);
        }
        Led::LcxlIndex { index } => {
            out.push(vec![
                0xf0,
                0x00,
                0x20,
                0x29,
                0x02,
                0x11,
                0x78,
                lcxl_template & 15,
                index,
                lcxl_value(c),
                0xf7,
            ]);
        }
    }
}

/// Messages to send when a device is connected.
pub fn init_messages(profile: &str) -> Vec<Vec<u8>> {
    match profile {
        // Introduction message, mode 0x42 (Alternate Ableton Live), app version 1.0.0.
        "apc40_mk2" => vec![vec![
            0xf0, 0x47, 0x7f, 0x29, 0x60, 0x00, 0x04, 0x42, 0x01, 0x00, 0x00, 0xf7,
        ]],
        // Introduction message (Application/Configuration identifier 0x00).
        "apc_mini_mk2" => vec![vec![
            0xf0, 0x47, 0x7f, 0x4f, 0x60, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0xf7,
        ]],
        // Programmer mode.
        "launchpad_x" => vec![vec![0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 0x01, 0xf7]],
        // Enable DAW mode (note-on channel 16, note 0Ch, 7Fh).
        "launch_control_xl3" | "launch_control_3" => vec![vec![0x9f, 0x0c, 0x7f]],
        _ => Vec::new(),
    }
}

/// Messages to send before disconnecting.
pub fn exit_messages(profile: &str) -> Vec<Vec<u8>> {
    match profile {
        // Back to Live mode.
        "launchpad_x" => vec![vec![0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 0x00, 0xf7]],
        // Disable DAW mode → back to standalone (MIDI) mode.
        "launch_control_xl3" | "launch_control_3" => vec![vec![0x9f, 0x0c, 0x00]],
        _ => Vec::new(),
    }
}
