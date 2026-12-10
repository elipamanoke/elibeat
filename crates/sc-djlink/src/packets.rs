//! Pro DJ Link packet parsing and building.
//!
//! Offsets: **V** = verified against the MIT-licensed `prodjlink-rs` 0.2
//! implementation; **U** = from community protocol documentation, not
//! independently cross-checked here. **V²** = cross-checked against the
//! capture-derived documentation of `prolink-proto` 0.5 (GPL, used as a fact
//! reference only). Only V/V² fields drive the master clock.
//!
//! | Packet | Field                 | Offset     | Encoding                         | |
//! |--------|-----------------------|------------|----------------------------------|---|
//! | all    | magic "Qspt1WmJOL"    | 0x00–0x09  | bytes                            | V |
//! | all    | packet type           | 0x0a       | u8                               | V |
//! | 0x06   | device name           | 0x0c–0x1f  | ASCII, NUL padded                | V |
//! | 0x06   | device number         | 0x24       | u8                               | V |
//! | 0x06   | device type           | 0x25       | u8                               | V |
//! | 0x06   | MAC / IP              | 0x26 / 0x2c| 6 / 4 bytes                      | V |
//! | 0x28   | device name           | 0x0b–0x1f  | ASCII                            | V |
//! | 0x28   | device number         | 0x21       | u8 (repeated at 0x5f)            | V |
//! | 0x28   | length field          | 0x22–0x23  | u16 BE = 0x003c (total 0x60)     | V |
//! | 0x28   | next beat … 8th beat  | 0x24–0x3b  | 6 × u32 BE ms                    | U |
//! | 0x28   | pitch                 | 0x54–0x57  | u32 BE, 0x100000 = ±0 %          | V |
//! | 0x28   | track BPM             | 0x5a–0x5b  | u16 BE, BPM × 100                | V |
//! | 0x28   | beat within bar       | 0x5c       | u8, 1–4                          | V |
//! | 0x0a   | device number         | 0x21       | u8                               | V |
//! | 0x0a   | track source player   | 0x28       | u8                               | V |
//! | 0x0a   | track source slot     | 0x29       | u8                               | V |
//! | 0x0a   | track type            | 0x2a       | u8 (1 rekordbox, 2 file, 5 CD, 6 stream) | V² |
//! | 0x0a   | rekordbox track id    | 0x2c–0x2f  | u32 BE                           | V |
//! | 0x0a   | play state P1         | 0x7b       | u8 (3 = playing, 5 = paused …)   | V |
//! | 0x0a   | flags F               | 0x89       | 0x40 play, 0x20 master, 0x08 on-air, 0x10 sync (U) | V |
//! | 0x0a   | pitch                 | 0x8c–0x8f  | u32 BE, 0x100000 = ±0 %          | V² |
//! | 0x0a   | track BPM             | 0x92–0x93  | u16 BE, BPM × 100                | V |
//! | 0x0a   | beat number           | 0xa0–0xa3  | u32 BE, from 1; 0xffffffff = none | V² |
//! | 0x0a   | beat within bar       | 0xa6       | u8, 1–4                          | V |

use std::net::Ipv4Addr;

pub const MAGIC: [u8; 10] = *b"Qspt1WmJOL";
pub const PORT_ANNOUNCE: u16 = 50000;
pub const PORT_BEAT: u16 = 50001;
pub const PORT_STATUS: u16 = 50002;

pub const TYPE_KEEPALIVE: u8 = 0x06;
pub const TYPE_BEAT: u8 = 0x28;
pub const TYPE_CDJ_STATUS: u8 = 0x0a;
/// Pitch value meaning ±0 %.
pub const PITCH_NORMAL: u32 = 0x0010_0000;

#[derive(Debug, Clone, PartialEq)]
pub struct KeepAlive {
    pub name: String,
    pub device: u8,
    pub device_type: u8,
    pub mac: [u8; 6],
    pub ip: Ipv4Addr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Beat {
    pub name: String,
    pub device: u8,
    /// ms until next beat, 2nd beat, next bar, 4th beat, 2nd bar, 8th beat (U).
    pub upcoming_ms: [u32; 6],
    pub pitch_raw: u32,
    pub bpm_raw: u16,
    /// 1–4
    pub beat_in_bar: u8,
}

impl Beat {
    /// Pitch as a multiplier (1.0 = ±0 %).
    pub fn pitch(&self) -> f64 {
        self.pitch_raw as f64 / PITCH_NORMAL as f64
    }
    pub fn track_bpm(&self) -> f64 {
        self.bpm_raw as f64 / 100.0
    }
    /// Effective tempo the audience hears (track BPM × pitch).
    pub fn effective_bpm(&self) -> f64 {
        self.track_bpm() * self.pitch()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CdjStatus {
    pub name: String,
    pub device: u8,
    pub track_device: u8,
    pub track_slot: u8,
    /// 1 rekordbox, 2 unanalysed, 5 CD audio, 6 streaming (V, prolink-proto).
    pub track_type: u8,
    pub track_id: u32,
    pub play_state: u8,
    /// Pitch multiplier raw, 0x100000 = ±0 % (V, prolink-proto: 0x8c).
    pub pitch_raw: Option<u32>,
    pub flags: u8,
    pub bpm_raw: Option<u16>,
    pub beat_number: Option<u32>,
    pub beat_in_bar: Option<u8>,
}

impl CdjStatus {
    pub fn pitch(&self) -> Option<f64> {
        self.pitch_raw.map(|p| p as f64 / PITCH_NORMAL as f64)
    }
    /// A rekordbox-analysed track is loaded (metadata available via dbserver).
    pub fn has_rekordbox_track(&self) -> bool {
        self.track_id != 0 && self.track_type == 1
    }
    pub fn is_playing(&self) -> bool {
        self.flags & 0x40 != 0
    }
    pub fn is_master(&self) -> bool {
        self.flags & 0x20 != 0
    }
    pub fn is_on_air(&self) -> bool {
        self.flags & 0x08 != 0
    }
    pub fn is_synced(&self) -> bool {
        self.flags & 0x10 != 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    KeepAlive(KeepAlive),
    Beat(Beat),
    CdjStatus(CdjStatus),
    Other {
        kind: u8,
        device: Option<u8>,
        len: usize,
    },
}

fn ascii(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}
fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Parse a datagram. Returns `None` for non-DJ-Link traffic or malformed packets.
pub fn parse(b: &[u8]) -> Option<Packet> {
    if b.len() < 0x0b || b[..10] != MAGIC {
        return None;
    }
    let kind = b[0x0a];
    match kind {
        TYPE_KEEPALIVE if b.len() >= 0x30 => Some(Packet::KeepAlive(KeepAlive {
            name: ascii(&b[0x0c..0x20]),
            device: b[0x24],
            device_type: b[0x25],
            mac: [b[0x26], b[0x27], b[0x28], b[0x29], b[0x2a], b[0x2b]],
            ip: Ipv4Addr::new(b[0x2c], b[0x2d], b[0x2e], b[0x2f]),
        })),
        TYPE_BEAT if b.len() >= 0x60 => {
            let beat_in_bar = b[0x5c];
            let bpm_raw = be16(b, 0x5a);
            if !(1..=4).contains(&beat_in_bar) || bpm_raw == 0 || bpm_raw == 0xffff {
                return None;
            }
            let mut upcoming_ms = [0u32; 6];
            for (i, u) in upcoming_ms.iter_mut().enumerate() {
                *u = be32(b, 0x24 + 4 * i);
            }
            Some(Packet::Beat(Beat {
                name: ascii(&b[0x0b..0x1f]),
                device: b[0x21],
                upcoming_ms,
                pitch_raw: be32(b, 0x54),
                bpm_raw,
                beat_in_bar,
            }))
        }
        TYPE_CDJ_STATUS if b.len() >= 0x8a => Some(Packet::CdjStatus(CdjStatus {
            name: ascii(&b[0x0b..0x1f]),
            device: b[0x21],
            track_device: b[0x28],
            track_slot: b[0x29],
            track_type: b[0x2a],
            track_id: be32(b, 0x2c),
            play_state: b[0x7b],
            pitch_raw: (b.len() >= 0x90).then(|| be32(b, 0x8c)).filter(|&v| v != 0),
            flags: b[0x89],
            bpm_raw: (b.len() > 0x93)
                .then(|| be16(b, 0x92))
                .filter(|&v| v != 0 && v != 0xffff),
            beat_number: (b.len() > 0xa3)
                .then(|| be32(b, 0xa0))
                .filter(|&v| v != 0xffff_ffff),
            beat_in_bar: (b.len() > 0xa6)
                .then(|| b[0xa6])
                .filter(|v| (1..=4).contains(v)),
        })),
        _ => Some(Packet::Other {
            kind,
            device: (b.len() > 0x21).then(|| b[0x21]),
            len: b.len(),
        }),
    }
}

fn header(buf: &mut Vec<u8>, kind: u8, name: &str, name_at: usize, name_end: usize) {
    buf.clear();
    buf.extend_from_slice(&MAGIC);
    buf.push(kind);
    buf.resize(name_end, 0);
    for (i, c) in name.bytes().take(name_end - name_at).enumerate() {
        buf[name_at + i] = c;
    }
}

/// Build a beat packet (simulator / tests).
pub fn build_beat(device: u8, name: &str, bpm: f64, pitch: f64, beat_in_bar: u8) -> Vec<u8> {
    let mut b = Vec::with_capacity(0x60);
    header(&mut b, TYPE_BEAT, name, 0x0b, 0x1f);
    b.resize(0x60, 0);
    b[0x1f] = 0x01;
    b[0x20] = 0x00;
    b[0x21] = device;
    b[0x22..0x24].copy_from_slice(&0x003cu16.to_be_bytes());
    let eff = bpm * pitch;
    let beat_ms = (60_000.0 / eff) as u32;
    let bb = beat_in_bar.clamp(1, 4) as u32;
    let ups = [
        beat_ms,
        2 * beat_ms,
        (5 - bb) * beat_ms,
        4 * beat_ms,
        (9 - bb) * beat_ms,
        8 * beat_ms,
    ];
    for (i, u) in ups.iter().enumerate() {
        b[0x24 + 4 * i..0x28 + 4 * i].copy_from_slice(&u.to_be_bytes());
    }
    let p = (pitch * PITCH_NORMAL as f64).round() as u32;
    b[0x54..0x58].copy_from_slice(&p.to_be_bytes());
    b[0x5a..0x5c].copy_from_slice(&((bpm * 100.0).round() as u16).to_be_bytes());
    b[0x5c] = beat_in_bar;
    b[0x5f] = device;
    b
}

/// Build a CDJ status packet (simulator / tests).
#[allow(clippy::too_many_arguments)]
pub fn build_status(
    device: u8,
    name: &str,
    playing: bool,
    master: bool,
    track_id: u32,
    bpm: f64,
    beat: u32,
    beat_in_bar: u8,
) -> Vec<u8> {
    let mut b = Vec::with_capacity(0xd4);
    header(&mut b, TYPE_CDJ_STATUS, name, 0x0b, 0x1f);
    b.resize(0xd4, 0);
    b[0x20] = 0x01;
    b[0x21] = device;
    b[0x22..0x24].copy_from_slice(&0x00d4u16.to_be_bytes());
    b[0x28] = device;
    b[0x29] = 3; // USB
    b[0x2a] = 1; // rekordbox track
    b[0x2c..0x30].copy_from_slice(&track_id.to_be_bytes());
    b[0x7b] = if playing { 3 } else { 5 };
    b[0x89] = (if playing { 0x40 } else { 0 }) | (if master { 0x20 } else { 0 }) | 0x08;
    b[0x8c..0x90].copy_from_slice(&PITCH_NORMAL.to_be_bytes());
    b[0x92..0x94].copy_from_slice(&((bpm * 100.0).round() as u16).to_be_bytes());
    b[0xa0..0xa4].copy_from_slice(&beat.to_be_bytes());
    b[0xa6] = beat_in_bar;
    b
}

/// Build a keep-alive / announcement packet (announce mode, simulator).
/// Layout as used by `prodjlink-rs` (54 bytes).
pub fn build_keepalive(device: u8, name: &str, mac: [u8; 6], ip: Ipv4Addr, peers: u8) -> Vec<u8> {
    let mut b = Vec::with_capacity(0x36);
    header(&mut b, TYPE_KEEPALIVE, name, 0x0c, 0x20);
    b[0x0b] = 0x00;
    b.resize(0x36, 0);
    b[0x0b] = 0x00;
    // 0x0b–0x0d fixed 00 00 10 in front of the name; name starts at 0x0c in readers.
    b[0x20] = 0x01;
    b[0x21] = 0x02;
    b[0x22..0x24].copy_from_slice(&0x0036u16.to_be_bytes());
    b[0x24] = device;
    b[0x25] = 0x01;
    b[0x26..0x2c].copy_from_slice(&mac);
    b[0x2c..0x30].copy_from_slice(&ip.octets());
    b[0x30] = 0x30;
    b[0x31] = peers;
    b[0x32..0x35].copy_from_slice(&[0x00, 0x00, 0x01]);
    b[0x35] = 0x01;
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_roundtrip_and_offsets() {
        let b = build_beat(3, "CDJ-3000", 128.0, 1.02, 2);
        assert_eq!(b.len(), 0x60);
        assert_eq!(&b[..10], b"Qspt1WmJOL");
        assert_eq!(b[0x0a], 0x28);
        assert_eq!(b[0x21], 3);
        assert_eq!(&b[0x5a..0x5c], &12800u16.to_be_bytes());
        let Some(Packet::Beat(p)) = parse(&b) else {
            panic!()
        };
        assert_eq!(p.device, 3);
        assert_eq!(p.name, "CDJ-3000");
        assert_eq!(p.beat_in_bar, 2);
        assert!((p.effective_bpm() - 130.56).abs() < 0.01);
    }

    #[test]
    fn status_flags() {
        let b = build_status(2, "CDJ-2000NXS2", true, true, 1234, 124.0, 77, 1);
        let Some(Packet::CdjStatus(s)) = parse(&b) else {
            panic!()
        };
        assert!(s.is_playing() && s.is_master() && s.is_on_air());
        assert_eq!(s.track_id, 1234);
        assert_eq!(s.bpm_raw, Some(12400));
        assert_eq!(s.beat_number, Some(77));
        assert_eq!(s.beat_in_bar, Some(1));
    }

    #[test]
    fn keepalive_roundtrip() {
        let b = build_keepalive(
            7,
            "SYNC CORE",
            [2, 0xc0, 0x11, 1, 2, 3],
            Ipv4Addr::new(169, 254, 1, 2),
            3,
        );
        let Some(Packet::KeepAlive(k)) = parse(&b) else {
            panic!()
        };
        assert_eq!(k.device, 7);
        assert_eq!(k.name, "SYNC CORE");
        assert_eq!(k.ip, Ipv4Addr::new(169, 254, 1, 2));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(b"hello world, not dj link at all").is_none());
        let mut b = build_beat(1, "x", 120.0, 1.0, 1);
        b[0x5c] = 9; // invalid beat-in-bar
        assert!(parse(&b).is_none());
        assert!(parse(&b[..0x40]).is_some_and(|p| matches!(p, Packet::Other { .. })));
    }
}
