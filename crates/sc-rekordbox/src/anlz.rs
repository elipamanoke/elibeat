//! Parser for rekordbox analysis files (`ANLZnnnn.DAT` / `.EXT` / `.2EX`).
//!
//! Written from scratch. Layout facts come from the public crate-digger
//! Kaitai schema as documented in the GPL `prolink-rekordbox` 0.5 crate
//! (used as a fact reference only, no code copied). **No real ANLZ file was
//! available**; the tests build synthetic files. Verify on your own stick
//! with `sync-core rekordbox inspect <usb-root>`.
//!
//! | Structure | Layout (big-endian) |
//! |---|---|
//! | file | `"PMAI"`, u32 header length, u32 file length; tags start at header length |
//! | tag | fourcc, u32 header length, u32 total length; "body" = bytes after the 12-byte common header |
//! | `PQTZ` beat grid | body: u32, u32, u32 count, then count × (u16 beat-in-bar, u16 tempo×100, u32 time ms) |
//! | `PWAV` preview | body: u32 length, u32, then length bytes: height = b & 0x1f, whiteness = b >> 5 |
//! | `PCOB` cue list | body: u32 list type (0 memory, 1 hot), u16, u16 count, u32, then `PCPT` entries |
//! | `PCPT` entry | fourcc, u32 hdr, u32 len, u32 hot cue, u32 status, u32, u16, u16, u8 type (1 point, 2 loop), 3 bytes, u32 time ms, u32 loop time ms, … |
//! | `PCO2` cue list | body: u32 list type, u16 count, u16, then `PCP2` entries |
//! | `PCP2` entry | fourcc, u32 hdr, u32 len, u32 hot cue, u8 type, 3 bytes, u32 time, u32 loop time, u8 colour id, 7 bytes, u16 loop num, u16 loop den (40 bytes); if len > 43: u32 comment length + UTF-16BE comment; then optional colour index, R, G, B |
//! | `PSSI` phrases | body: u32 entry length (24), u16 count, then — XOR-masked by rekordbox 6 if the mood word > 20 — u16 mood, 6 bytes, u16 end beat, 2 bytes, u8 bank, u8, count × 24-byte phrases |
//! | phrase entry | u16 index, u16 beat, u16 kind, u8, u8 k1, u8, u8 k2, u8, u8 b, u16 beat2, u16 beat3, u16 beat4, u8, u8 k3, u8, u8 fill, u16 fill beat |
//!
//! PSSI mask: byte `i` (counted from the mood word) is XORed with
//! `KEY[i % 19] + phrase_count` (wrapping), KEY as below.

use sc_track::{BeatGrid, Cue, CueKind, GridBeat, Phrase, PhraseMood, WaveformPreview};

const PSSI_KEY: [u8; 19] = [
    0xcb, 0xe1, 0xee, 0xfa, 0xe5, 0xee, 0xad, 0xee, 0xe9, 0xd2, 0xe9, 0xeb, 0xe1, 0xe9, 0xf3, 0xe8,
    0xe9, 0xf4, 0xe1,
];

#[derive(Debug, thiserror::Error)]
pub enum AnlzError {
    #[error("not an ANLZ file (magic {0:?})")]
    BadMagic([u8; 4]),
    #[error("truncated ANLZ file")]
    Truncated,
}

/// One raw tag.
#[derive(Debug, Clone)]
pub struct RawTag<'a> {
    pub fourcc: [u8; 4],
    pub header_len: u32,
    /// Bytes after the 12-byte common header up to total length.
    pub body: &'a [u8],
}

impl RawTag<'_> {
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.fourcc).into_owned()
    }
}

/// Everything decoded from one or more analysis files of a track.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnlzData {
    pub path: Option<String>,
    pub grid: Option<BeatGrid>,
    /// From PCOB (DAT) – used only if no PCO2 list is present.
    pub cues_basic: Vec<Cue>,
    /// From PCO2 (EXT) – with comments and colours.
    pub cues_ext: Vec<Cue>,
    pub phrases: Vec<Phrase>,
    pub mood: Option<PhraseMood>,
    pub waveform: Option<WaveformPreview>,
    /// Names of all tags found (for `inspect`).
    pub tags: Vec<String>,
    /// PSSI was XOR-masked.
    pub phrases_masked: bool,
}

impl AnlzData {
    pub fn cues(&self) -> Vec<Cue> {
        let mut c = if self.cues_ext.is_empty() {
            self.cues_basic.clone()
        } else {
            self.cues_ext.clone()
        };
        c.sort_by_key(|c| (c.time_ms, c.hot_cue));
        c
    }

    /// Merge another file of the same track (DAT + EXT).
    pub fn merge(&mut self, o: AnlzData) {
        self.path = self.path.take().or(o.path);
        self.grid = self.grid.take().or(o.grid);
        if self.cues_basic.is_empty() {
            self.cues_basic = o.cues_basic;
        }
        if self.cues_ext.is_empty() {
            self.cues_ext = o.cues_ext;
        }
        if self.phrases.is_empty() {
            self.phrases = o.phrases;
            self.mood = o.mood;
            self.phrases_masked = o.phrases_masked;
        }
        self.waveform = self.waveform.take().or(o.waveform);
        self.tags.extend(o.tags);
    }
}

fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Split a file into tags.
pub fn tags(data: &[u8]) -> Result<Vec<RawTag<'_>>, AnlzError> {
    let magic: [u8; 4] = data
        .get(..4)
        .ok_or(AnlzError::Truncated)?
        .try_into()
        .unwrap_or_default();
    if &magic != b"PMAI" {
        return Err(AnlzError::BadMagic(magic));
    }
    let mut off = be32(data, 4).ok_or(AnlzError::Truncated)? as usize;
    let mut out = Vec::new();
    while off + 12 <= data.len() {
        let fourcc: [u8; 4] = data[off..off + 4].try_into().unwrap_or_default();
        let header_len = be32(data, off + 4).unwrap_or(0);
        let total = be32(data, off + 8).unwrap_or(0) as usize;
        if total < 12 || (header_len as usize) > total || off + total > data.len() {
            break; // corrupt tail: keep what we have
        }
        out.push(RawTag {
            fourcc,
            header_len,
            body: &data[off + 12..off + total],
        });
        off += total;
    }
    Ok(out)
}

pub fn parse(data: &[u8]) -> Result<AnlzData, AnlzError> {
    let mut d = AnlzData::default();
    for t in tags(data)? {
        d.tags.push(t.name());
        match &t.fourcc {
            b"PPTH" => d.path = parse_path(t.body),
            b"PQTZ" => d.grid = parse_pqtz(t.body),
            b"PWAV" => d.waveform = parse_pwav(t.body),
            b"PCOB" => d.cues_basic.extend(parse_pcob(t.body)),
            b"PCO2" => d.cues_ext.extend(parse_pco2(t.body)),
            b"PSSI" => {
                if let Some((mood, phrases, masked)) = parse_pssi(t.body) {
                    d.mood = Some(mood);
                    d.phrases = phrases;
                    d.phrases_masked = masked;
                }
            }
            _ => {}
        }
    }
    Ok(d)
}

/// Parse a blob that is either a whole ANLZ file or a single raw tag
/// (fourcc, header length, total length, …) as a player's dbserver returns
/// it for an analysis-tag request.
pub fn parse_blob(blob: &[u8]) -> Option<AnlzData> {
    if blob.starts_with(b"PMAI") {
        return parse(blob).ok();
    }
    if blob.len() < 12 {
        return None;
    }
    let mut file = b"PMAI".to_vec();
    file.extend_from_slice(&12u32.to_be_bytes());
    file.extend_from_slice(&(12 + blob.len() as u32).to_be_bytes());
    file.extend_from_slice(blob);
    parse(&file).ok()
}

/// rekordbox phrase-kind code for a normalised kind name (inverse of the
/// parser's table).
pub fn phrase_code(mood: PhraseMood, kind: &str) -> u16 {
    match (mood, kind) {
        (_, "intro") => 1,
        (PhraseMood::High, "up") => 2,
        (PhraseMood::High, "down") => 3,
        (PhraseMood::High, "chorus") => 5,
        (PhraseMood::High, "outro") => 6,
        (PhraseMood::Mid, k) if k.starts_with("verse") => {
            1 + k[5..].parse::<u16>().unwrap_or(1).clamp(1, 6)
        }
        (PhraseMood::Low, "verse1") => 2,
        (PhraseMood::Low, "verse2") => 5,
        (_, "bridge") => 8,
        (_, "chorus") => 9,
        (_, "outro") => 10,
        _ => 0,
    }
}

fn utf16be(b: &[u8]) -> String {
    let mut u: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_be_bytes(*p))
        .collect();
    while u.last() == Some(&0) {
        u.pop();
    }
    String::from_utf16_lossy(&u)
}

fn parse_path(body: &[u8]) -> Option<String> {
    let len = be32(body, 0)? as usize;
    Some(utf16be(body.get(4..4 + len)?))
}

fn parse_pqtz(body: &[u8]) -> Option<BeatGrid> {
    let n = be32(body, 8)? as usize;
    let entries = body.get(12..12 + n.checked_mul(8)?)?;
    let beats: Vec<GridBeat> = entries
        .as_chunks::<8>()
        .0
        .iter()
        .map(|e| GridBeat {
            beat_in_bar: u16::from_be_bytes([e[0], e[1]]) as u8,
            tempo_x100: u16::from_be_bytes([e[2], e[3]]),
            time_ms: u32::from_be_bytes([e[4], e[5], e[6], e[7]]),
        })
        .collect();
    (!beats.is_empty()).then(|| BeatGrid::new(beats))
}

fn parse_pwav(body: &[u8]) -> Option<WaveformPreview> {
    let n = be32(body, 0)? as usize;
    let cols = body.get(8..8 + n)?;
    Some(WaveformPreview {
        heights: cols.iter().map(|b| b & 0x1f).collect(),
        whiteness: cols.iter().map(|b| b >> 5).collect(),
    })
}

fn cue(hot: u32, ty: u8, time: u32, loop_time: u32) -> Cue {
    let is_loop = ty == 2 && loop_time > time;
    Cue {
        kind: if is_loop {
            CueKind::Loop
        } else if hot > 0 {
            CueKind::Hot
        } else {
            CueKind::Memory
        },
        hot_cue: hot.min(255) as u8,
        time_ms: time,
        loop_end_ms: is_loop.then_some(loop_time),
        comment: String::new(),
        color: None,
    }
}

fn parse_pcob(body: &[u8]) -> Vec<Cue> {
    let mut out = Vec::new();
    let Some(count) = be16(body, 6) else {
        return out;
    };
    let mut off = 12;
    for _ in 0..count {
        let Some(e) = body.get(off..) else { break };
        if e.get(..4) != Some(b"PCPT") {
            break;
        }
        let Some(len) = be32(e, 8).map(|v| v as usize) else {
            break;
        };
        let (Some(hot), Some(status), Some(ty), Some(time), Some(lt)) = (
            be32(e, 12),
            be32(e, 16),
            e.get(28).copied(),
            be32(e, 32),
            be32(e, 36),
        ) else {
            break;
        };
        if status != 0 {
            out.push(cue(hot, ty, time, lt));
        }
        if len < 12 {
            break;
        }
        off += len;
    }
    out
}

fn parse_pco2(body: &[u8]) -> Vec<Cue> {
    let mut out = Vec::new();
    let Some(count) = be16(body, 4) else {
        return out;
    };
    let mut off = 8;
    for _ in 0..count {
        let Some(e) = body.get(off..) else { break };
        if e.get(..4) != Some(b"PCP2") {
            break;
        }
        let Some(len) = be32(e, 8).map(|v| v as usize) else {
            break;
        };
        let (Some(hot), Some(ty), Some(time), Some(lt)) =
            (be32(e, 12), e.get(16).copied(), be32(e, 20), be32(e, 24))
        else {
            break;
        };
        let mut c = cue(hot, ty, time, lt);
        // fixed part is 40 bytes (… u16 loop num @0x24, u16 loop den @0x26)
        if len > 43
            && let Some(clen) = be32(e, 40).map(|v| v as usize)
        {
            if let Some(cb) = e.get(44..44 + clen) {
                c.comment = utf16be(cb);
            }
            let p = 44 + clen;
            // colour index, then R G B
            if len >= p + 4
                && let Some(rgb) = e.get(p + 1..p + 4)
            {
                c.color = Some([rgb[0], rgb[1], rgb[2]]);
            }
        }
        out.push(c);
        if len < 12 {
            break;
        }
        off += len;
    }
    out
}

fn phrase_kind(mood: u16, kind: u16) -> String {
    match (mood, kind) {
        (_, 1) => "intro".into(),
        (1, 2) => "up".into(),
        (1, 3) => "down".into(),
        (1, 5) => "chorus".into(),
        (1, 6) => "outro".into(),
        (2, 2..=7) => format!("verse{}", kind - 1),
        (3, 2..=4) => "verse1".into(),
        (3, 5..=7) => "verse2".into(),
        (2 | 3, 8) => "bridge".into(),
        (2 | 3, 9) => "chorus".into(),
        (2 | 3, 10) => "outro".into(),
        _ => format!("kind{kind}"),
    }
}

/// Returns (mood, phrases, was_masked).
fn parse_pssi(body: &[u8]) -> Option<(PhraseMood, Vec<Phrase>, bool)> {
    let entry_len = be32(body, 0)? as usize;
    let count = be16(body, 4)?;
    let rest = body.get(6..)?;
    let masked = be16(rest, 0)? > 20;
    let plain: Vec<u8> = if masked {
        let add = (count % 256) as u8;
        rest.iter()
            .enumerate()
            .map(|(i, b)| b ^ PSSI_KEY[i % PSSI_KEY.len()].wrapping_add(add))
            .collect()
    } else {
        rest.to_vec()
    };
    let mood_raw = be16(&plain, 0)?;
    let end_beat = be16(&plain, 8)? as u32;
    let mood = match mood_raw {
        1 => PhraseMood::High,
        2 => PhraseMood::Mid,
        3 => PhraseMood::Low,
        _ => return None,
    };
    let entry_len = if entry_len >= 24 { entry_len } else { 24 };
    let mut raw = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let e = plain.get(14 + i * entry_len..14 + i * entry_len + 24)?;
        let beat = u16::from_be_bytes([e[2], e[3]]) as u32;
        let kind = u16::from_be_bytes([e[4], e[5]]);
        let fill = e[21];
        let fill_beat = u16::from_be_bytes([e[22], e[23]]) as u32;
        raw.push((
            beat,
            kind,
            (fill != 0 && fill_beat > 0).then_some(fill_beat),
        ));
    }
    let phrases = raw
        .iter()
        .enumerate()
        .map(|(i, &(beat, kind, fill))| Phrase {
            start_beat: beat,
            end_beat: raw
                .get(i + 1)
                .map(|n| n.0)
                .unwrap_or(end_beat.max(beat + 1)),
            kind: phrase_kind(mood_raw, kind),
            fill_start_beat: fill,
        })
        .collect();
    Some((mood, phrases, masked))
}

// --------------------------------------------------------------- writer ---

/// Build a synthetic ANLZ file (tests, simulator). The layouts mirror the
/// parser exactly.
pub mod build {
    fn tag(out: &mut Vec<u8>, fourcc: &[u8; 4], header_len: u32, body: &[u8]) {
        out.extend_from_slice(fourcc);
        out.extend_from_slice(&header_len.to_be_bytes());
        out.extend_from_slice(&(12 + body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
    }

    /// (hot cue, type, time, loop time, comment, rgb)
    pub type ExtCue<'a> = (u32, u8, u32, u32, &'a str, [u8; 3]);

    pub struct Builder {
        tags: Vec<u8>,
    }

    impl Default for Builder {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Builder {
        pub fn new() -> Self {
            Self { tags: Vec::new() }
        }
        pub fn path(mut self, p: &str) -> Self {
            let mut b = Vec::new();
            let s: Vec<u8> = p
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_be_bytes)
                .collect();
            b.extend_from_slice(&(s.len() as u32).to_be_bytes());
            b.extend_from_slice(&s);
            tag(&mut self.tags, b"PPTH", 16, &b);
            self
        }
        /// (beat_in_bar, tempo×100, time ms)
        pub fn beat_grid(mut self, beats: &[(u16, u16, u32)]) -> Self {
            let mut b = vec![0, 0, 0, 0, 0, 0x08, 0, 0];
            b.extend_from_slice(&(beats.len() as u32).to_be_bytes());
            for &(n, t, ms) in beats {
                b.extend_from_slice(&n.to_be_bytes());
                b.extend_from_slice(&t.to_be_bytes());
                b.extend_from_slice(&ms.to_be_bytes());
            }
            tag(&mut self.tags, b"PQTZ", 24, &b);
            self
        }
        pub fn preview(mut self, cols: &[u8]) -> Self {
            let mut b = (cols.len() as u32).to_be_bytes().to_vec();
            b.extend_from_slice(&0x0010_0000u32.to_be_bytes());
            b.extend_from_slice(cols);
            tag(&mut self.tags, b"PWAV", 20, &b);
            self
        }
        /// (hot cue, type 1/2, time, loop time)
        pub fn pcob(mut self, hot_list: bool, cues: &[(u32, u8, u32, u32)]) -> Self {
            let mut b = (hot_list as u32).to_be_bytes().to_vec();
            b.extend_from_slice(&0u16.to_be_bytes());
            b.extend_from_slice(&(cues.len() as u16).to_be_bytes());
            b.extend_from_slice(&0u32.to_be_bytes());
            for &(hot, ty, t, lt) in cues {
                b.extend_from_slice(b"PCPT");
                b.extend_from_slice(&28u32.to_be_bytes());
                b.extend_from_slice(&56u32.to_be_bytes());
                b.extend_from_slice(&hot.to_be_bytes());
                b.extend_from_slice(&1u32.to_be_bytes());
                b.extend_from_slice(&0x0010_0000u32.to_be_bytes());
                b.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]);
                b.push(ty);
                b.extend_from_slice(&[0x00, 0x03, 0xe8]);
                b.extend_from_slice(&t.to_be_bytes());
                b.extend_from_slice(&lt.to_be_bytes());
                b.extend_from_slice(&[0; 16]);
            }
            tag(&mut self.tags, b"PCOB", 24, &b);
            self
        }
        /// (hot cue, type, time, loop time, comment, rgb)
        pub fn pco2(mut self, cues: &[ExtCue<'_>]) -> Self {
            let mut b = 1u32.to_be_bytes().to_vec();
            b.extend_from_slice(&(cues.len() as u16).to_be_bytes());
            b.extend_from_slice(&0u16.to_be_bytes());
            for &(hot, ty, t, lt, comment, rgb) in cues {
                let cm: Vec<u8> = comment
                    .encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_be_bytes)
                    .collect();
                let len = 44 + cm.len() + 4 + 4;
                b.extend_from_slice(b"PCP2");
                b.extend_from_slice(&16u32.to_be_bytes());
                b.extend_from_slice(&(len as u32).to_be_bytes());
                b.extend_from_slice(&hot.to_be_bytes());
                b.push(ty);
                b.extend_from_slice(&[0x00, 0x03, 0xe8]);
                b.extend_from_slice(&t.to_be_bytes());
                b.extend_from_slice(&lt.to_be_bytes());
                b.push(0);
                b.extend_from_slice(&[0; 7]);
                b.extend_from_slice(&[0; 4]);
                b.extend_from_slice(&(cm.len() as u32).to_be_bytes());
                b.extend_from_slice(&cm);
                b.push(1);
                b.extend_from_slice(&rgb);
                b.extend_from_slice(&[0; 4]);
            }
            tag(&mut self.tags, b"PCO2", 20, &b);
            self
        }
        /// mood 1..3, end beat, phrases (beat, kind, fill beat)
        pub fn pssi(
            mut self,
            mood: u16,
            end_beat: u16,
            phrases: &[(u16, u16, u16)],
            mask: bool,
        ) -> Self {
            let count = phrases.len() as u16;
            let mut p = mood.to_be_bytes().to_vec();
            p.extend_from_slice(&[0; 6]);
            p.extend_from_slice(&end_beat.to_be_bytes());
            p.extend_from_slice(&[0; 2]);
            p.push(0);
            p.push(0);
            for (i, &(beat, kind, fill)) in phrases.iter().enumerate() {
                let mut e = [0u8; 24];
                e[0..2].copy_from_slice(&(i as u16 + 1).to_be_bytes());
                e[2..4].copy_from_slice(&beat.to_be_bytes());
                e[4..6].copy_from_slice(&kind.to_be_bytes());
                if fill > 0 {
                    e[21] = 1;
                    e[22..24].copy_from_slice(&fill.to_be_bytes());
                }
                p.extend_from_slice(&e);
            }
            if mask {
                let add = (count % 256) as u8;
                for (i, b) in p.iter_mut().enumerate() {
                    *b ^= super::PSSI_KEY[i % 19].wrapping_add(add);
                }
            }
            let mut b = 24u32.to_be_bytes().to_vec();
            b.extend_from_slice(&count.to_be_bytes());
            b.extend_from_slice(&p);
            tag(&mut self.tags, b"PSSI", 32, &b);
            self
        }
        /// The raw tags only (no PMAI header) – what a dbserver
        /// analysis-tag reply carries.
        pub fn raw_tags(self) -> Vec<u8> {
            self.tags
        }
        pub fn finish(self) -> Vec<u8> {
            let mut out = b"PMAI".to_vec();
            out.extend_from_slice(&28u32.to_be_bytes());
            out.extend_from_slice(&(28 + self.tags.len() as u32).to_be_bytes());
            out.resize(28, 0);
            out.extend_from_slice(&self.tags);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::build::Builder;
    use super::*;

    #[test]
    fn full_file() {
        let beats: Vec<(u16, u16, u32)> = (0..64)
            .map(|i| ((i % 4 + 1) as u16, 12800, 100 + i * 469))
            .collect();
        let data = Builder::new()
            .path("/Contents/a.mp3")
            .beat_grid(&beats)
            .preview(&[0b101_10001, 31, 0])
            .pcob(false, &[(0, 1, 100, 0)])
            .pcob(true, &[(1, 1, 5000, 0), (2, 2, 8000, 9876)])
            .finish();
        let d = parse(&data).unwrap();
        assert_eq!(d.path.as_deref(), Some("/Contents/a.mp3"));
        let g = d.grid.as_ref().unwrap();
        assert_eq!(g.len(), 64);
        assert_eq!(g.time_ms(2), Some(569));
        assert_eq!(g.tempo_at(1), Some(128.0));
        let w = d.waveform.as_ref().unwrap();
        assert_eq!(w.heights, vec![0b10001, 31, 0]);
        assert_eq!(w.whiteness, vec![0b101, 0, 0]);
        let c = d.cues();
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].kind, CueKind::Memory);
        assert_eq!(c[1].kind, CueKind::Hot);
        assert_eq!(c[1].label(), "A");
        assert_eq!(c[2].kind, CueKind::Loop);
        assert_eq!(c[2].loop_end_ms, Some(9876));
        assert_eq!(d.tags, vec!["PPTH", "PQTZ", "PWAV", "PCOB", "PCOB"]);
    }

    #[test]
    fn ext_cues_and_phrases() {
        for mask in [false, true] {
            let data = Builder::new()
                .pco2(&[(1, 1, 1234, 0, "Drop!", [255, 0, 10])])
                .pssi(
                    1,
                    257,
                    &[(1, 1, 0), (33, 2, 61), (65, 3, 0), (129, 5, 0), (225, 6, 0)],
                    mask,
                )
                .finish();
            let d = parse(&data).unwrap();
            assert_eq!(d.phrases_masked, mask);
            let c = &d.cues_ext[0];
            assert_eq!(c.comment, "Drop!");
            assert_eq!(c.color, Some([255, 0, 10]));
            assert_eq!(c.time_ms, 1234);
            assert_eq!(d.mood, Some(PhraseMood::High));
            let kinds: Vec<&str> = d.phrases.iter().map(|p| p.kind.as_str()).collect();
            assert_eq!(kinds, ["intro", "up", "down", "chorus", "outro"]);
            assert_eq!(d.phrases[1].start_beat, 33);
            assert_eq!(d.phrases[1].end_beat, 65);
            assert_eq!(d.phrases[1].fill_start_beat, Some(61));
            assert_eq!(d.phrases[4].end_beat, 257);
        }
    }

    #[test]
    fn single_tag_blob_and_codes() {
        let raw = Builder::new()
            .pssi(
                3,
                100,
                &[(1, 1, 0), (17, phrase_code(PhraseMood::Low, "verse2"), 0)],
                true,
            )
            .raw_tags();
        let d = parse_blob(&raw).unwrap();
        assert_eq!(d.phrases[1].kind, "verse2");
        assert_eq!(phrase_code(PhraseMood::Mid, "verse3"), 4);
        assert!(parse_blob(b"short").is_none());
    }

    #[test]
    fn mood_labels() {
        assert_eq!(phrase_kind(2, 3), "verse2");
        assert_eq!(phrase_kind(3, 6), "verse2");
        assert_eq!(phrase_kind(3, 9), "chorus");
        assert_eq!(phrase_kind(2, 8), "bridge");
    }

    #[test]
    fn garbage_is_rejected_or_tolerated() {
        assert!(parse(b"XXXX").is_err());
        assert!(parse(b"PM").is_err());
        let mut d = Builder::new().beat_grid(&[(1, 12000, 0)]).finish();
        d.truncate(d.len() - 3);
        let r = parse(&d).unwrap();
        assert!(r.grid.is_none());
    }
}
