//! # sc-track – the shared track model
//!
//! One representation of "what is loaded on a player", independent of where
//! the information came from:
//!
//! * **live** from a player's dbserver (`sc-djlink::dbserver`): metadata,
//!   beat grid, cue points, preview waveform;
//! * **offline** from a rekordbox USB/SD export (`sc-rekordbox`): the same
//!   plus song-structure phrases.
//!
//! Positions are in **milliseconds of track time** (as rekordbox stores them)
//! and in **beat numbers** counting from 1 (as CDJ status packets report
//! them). The beat grid converts between the two.

use serde::{Deserialize, Serialize};

/// One beat of a rekordbox beat grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridBeat {
    /// 1–4, position within the bar.
    pub beat_in_bar: u8,
    /// Track tempo at this beat, BPM × 100.
    pub tempo_x100: u16,
    /// Track time of the beat in milliseconds.
    pub time_ms: u32,
}

/// A beat grid. Index `i` is beat number `i + 1`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BeatGrid {
    pub beats: Vec<GridBeat>,
    /// Bar number (from 1) of every beat; derived, see [`BeatGrid::new`].
    #[serde(skip)]
    bars: Vec<u32>,
}

impl BeatGrid {
    pub fn new(beats: Vec<GridBeat>) -> Self {
        let mut g = Self {
            beats,
            bars: Vec::new(),
        };
        g.index();
        g
    }

    /// Rebuild derived data (call after deserialising).
    pub fn index(&mut self) {
        self.bars.clear();
        self.bars.reserve(self.beats.len());
        let mut bar = 0u32;
        for (i, b) in self.beats.iter().enumerate() {
            if b.beat_in_bar == 1 || i == 0 {
                bar += 1;
            }
            self.bars.push(bar);
        }
    }

    pub fn len(&self) -> usize {
        self.beats.len()
    }
    pub fn is_empty(&self) -> bool {
        self.beats.is_empty()
    }

    /// Beat `n` (counting from 1).
    pub fn beat(&self, n: u32) -> Option<&GridBeat> {
        self.beats.get((n as usize).checked_sub(1)?)
    }

    /// Track time in ms of beat `n` (from 1).
    pub fn time_ms(&self, n: u32) -> Option<u32> {
        self.beat(n).map(|b| b.time_ms)
    }

    /// Bar number (from 1) containing beat `n`.
    pub fn bar_of(&self, n: u32) -> Option<u32> {
        if self.bars.len() != self.beats.len() {
            return None;
        }
        self.bars.get((n as usize).checked_sub(1)?).copied()
    }

    /// The beat number (from 1) at or before `ms`; `None` before the first beat.
    pub fn beat_at_ms(&self, ms: f64) -> Option<u32> {
        let idx = self.beats.partition_point(|b| (b.time_ms as f64) <= ms);
        if idx == 0 { None } else { Some(idx as u32) }
    }

    /// Fractional beat position at `ms` (beat 1 at its grid time = 1.0),
    /// interpolated between grid beats and extrapolated past the ends with the
    /// local tempo.
    pub fn position_at_ms(&self, ms: f64) -> Option<f64> {
        let n = self.beats.len();
        if n == 0 {
            return None;
        }
        let i = self.beats.partition_point(|b| (b.time_ms as f64) <= ms);
        let period = |b: &GridBeat| {
            if b.tempo_x100 > 0 {
                60_000.0 / (b.tempo_x100 as f64 / 100.0)
            } else {
                500.0
            }
        };
        if i == 0 {
            let b = &self.beats[0];
            return Some(1.0 + (ms - b.time_ms as f64) / period(b));
        }
        let a = &self.beats[i - 1];
        let span = if i < n {
            (self.beats[i].time_ms - a.time_ms).max(1) as f64
        } else {
            period(a)
        };
        Some(i as f64 + (ms - a.time_ms as f64) / span)
    }

    /// Tempo (BPM) at beat `n` according to the grid.
    pub fn tempo_at(&self, n: u32) -> Option<f64> {
        self.beat(n).map(|b| b.tempo_x100 as f64 / 100.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueKind {
    /// Memory point.
    Memory,
    /// Hot cue (A = 1, B = 2, …).
    Hot,
    /// Stored loop (memory or hot cue with a loop end).
    Loop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub kind: CueKind,
    /// 0 for memory points, 1 = A, 2 = B, … for hot cues.
    pub hot_cue: u8,
    pub time_ms: u32,
    /// Loop end, if this cue is a loop.
    pub loop_end_ms: Option<u32>,
    #[serde(default)]
    pub comment: String,
    /// RGB colour if the source provides one.
    #[serde(default)]
    pub color: Option<[u8; 3]>,
}

impl Cue {
    /// "A", "B", … for hot cues, "M" for memory points.
    pub fn label(&self) -> String {
        if self.hot_cue == 0 {
            "M".into()
        } else {
            ((b'A' + (self.hot_cue - 1).min(25)) as char).to_string()
        }
    }
}

/// rekordbox phrase analysis mood (overall style of the track).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhraseMood {
    High,
    Mid,
    Low,
}

/// One song-structure phrase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phrase {
    /// First beat (from 1).
    pub start_beat: u32,
    /// First beat after the phrase (exclusive).
    pub end_beat: u32,
    /// Normalised name, e.g. "intro", "up", "down", "chorus", "verse1",
    /// "bridge", "outro", "build_up", "drop".
    pub kind: String,
    /// Beat where a fill-in starts, if any.
    #[serde(default)]
    pub fill_start_beat: Option<u32>,
}

/// 400-column style preview waveform, heights 0–31.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WaveformPreview {
    pub heights: Vec<u8>,
    /// 0–7 "whiteness" per column if known.
    #[serde(default)]
    pub whiteness: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackMeta {
    /// rekordbox database id on its medium (not stable across media).
    pub rekordbox_id: u32,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub comment: String,
    /// Key name as written by rekordbox ("Am", "8A", …).
    #[serde(default)]
    pub key: String,
    pub duration_s: u32,
    /// Analysed track tempo (BPM).
    pub tempo: f64,
    /// File path on the medium, if known.
    #[serde(default)]
    pub path: String,
}

impl TrackMeta {
    /// Medium-independent identity used to bind show cues to a track:
    /// lowercase, whitespace-collapsed "artist — title — duration".
    /// Survives re-exporting to another stick (rekordbox ids do not).
    pub fn signature(&self) -> String {
        signature(&self.title, &self.artist, self.duration_s)
    }
}

pub fn signature(title: &str, artist: &str, duration_s: u32) -> String {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    format!("{}|{}|{}", norm(artist), norm(title), duration_s)
}

/// Everything known about one track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackData {
    pub meta: TrackMeta,
    #[serde(default)]
    pub grid: Option<BeatGrid>,
    #[serde(default)]
    pub cues: Vec<Cue>,
    #[serde(default)]
    pub phrases: Vec<Phrase>,
    #[serde(default)]
    pub mood: Option<PhraseMood>,
    #[serde(default)]
    pub waveform: Option<WaveformPreview>,
    /// Where this came from: "dbserver", "usb-export", "library".
    #[serde(default)]
    pub source: String,
}

impl TrackData {
    /// The phrase containing beat `n`.
    pub fn phrase_at(&self, n: u32) -> Option<&Phrase> {
        self.phrases
            .iter()
            .find(|p| n >= p.start_beat && n < p.end_beat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: u32, bpm: f64, first_ms: f64) -> BeatGrid {
        let p = 60_000.0 / bpm;
        BeatGrid::new(
            (0..n)
                .map(|i| GridBeat {
                    beat_in_bar: (i % 4 + 1) as u8,
                    tempo_x100: (bpm * 100.0) as u16,
                    time_ms: (first_ms + i as f64 * p).round() as u32,
                })
                .collect(),
        )
    }

    #[test]
    fn beat_lookup() {
        let g = grid(64, 120.0, 100.0);
        assert_eq!(g.time_ms(1), Some(100));
        assert_eq!(g.time_ms(3), Some(1100));
        assert_eq!(g.beat_at_ms(99.0), None);
        assert_eq!(g.beat_at_ms(100.0), Some(1));
        assert_eq!(g.beat_at_ms(1099.0), Some(2));
        assert_eq!(g.bar_of(1), Some(1));
        assert_eq!(g.bar_of(4), Some(1));
        assert_eq!(g.bar_of(5), Some(2));
        assert_eq!(g.time_ms(0), None);
        assert_eq!(g.time_ms(65), None);
        let p = g.position_at_ms(850.0).unwrap();
        assert!((p - 2.5).abs() < 1e-9, "{p}");
        let before = g.position_at_ms(-150.0).unwrap();
        assert!((before - 0.5).abs() < 1e-9);
    }

    #[test]
    fn bars_with_offset_downbeat() {
        let mut beats: Vec<GridBeat> = grid(10, 120.0, 0.0).beats;
        // grid starting on beat 3 of a bar
        for (i, b) in beats.iter_mut().enumerate() {
            b.beat_in_bar = ((i + 2) % 4 + 1) as u8;
        }
        let g = BeatGrid::new(beats);
        assert_eq!(g.bar_of(1), Some(1));
        assert_eq!(g.bar_of(2), Some(1));
        assert_eq!(g.bar_of(3), Some(2));
    }

    #[test]
    fn signature_normalises() {
        assert_eq!(
            signature("  My  Track ", "Artist", 301),
            signature("my track", "ARTIST", 301)
        );
    }

    #[test]
    fn serde_roundtrip_reindexes() {
        let g = grid(8, 128.0, 0.0);
        let s = serde_json::to_string(&g).unwrap();
        let mut back: BeatGrid = serde_json::from_str(&s).unwrap();
        assert_eq!(back.bar_of(5), None);
        back.index();
        assert_eq!(back.bar_of(5), Some(2));
    }
}
