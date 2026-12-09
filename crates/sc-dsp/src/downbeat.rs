//! Downbeat (bar start) classification from beat-synchronous features.
//!
//! For every tracked beat we compute features over the beat interval and
//! accumulate them per position-in-bar (index mod `beats_per_bar`) with an
//! exponential memory of ≈ 8 bars:
//!
//! * **Harmonic novelty** – cosine distance between the chroma (pitch-class
//!   profile, 120 Hz – 2 kHz, log-compressed, flat part removed) of consecutive beats. Chords and bass notes in
//!   dance music change on the bar line.
//! * **Snare/clap backbeat** – in 4/4 the backbeat falls on beats 2 and 4, so
//!   a position `d` is a good downbeat if `d+1` and `d+3` carry the snare and
//!   `d`, `d+2` don't.
//! * **Cymbal accent** – crashes mark phrase starts (air-band onset at the beat).
//!
//! The arg-max over positions is the bar offset. It only changes when a
//! challenger wins for two full bars (hysteresis), so a single fill can't move
//! the bar. A manual alignment by the user locks the offset.

pub const MAX_BPB: usize = 16;

pub struct DownbeatTracker {
    bpb: usize,
    harm: [f32; MAX_BPB],
    snare: [f32; MAX_BPB],
    air: [f32; MAX_BPB],
    kick: [f32; MAX_BPB],
    prev_chroma: [f32; 12],
    has_prev: bool,
    /// Beat index (mod bpb) that is the first beat of the bar.
    pub offset: usize,
    pub confidence: f32,
    challenger: Option<usize>,
    challenger_count: u32,
    beats_seen: u32,
    pub manual: bool,
    decay: f32,
}

impl DownbeatTracker {
    pub fn new(beats_per_bar: u8) -> Self {
        let bpb = (beats_per_bar as usize).clamp(1, MAX_BPB);
        Self {
            bpb,
            harm: [0.0; MAX_BPB],
            snare: [0.0; MAX_BPB],
            air: [0.0; MAX_BPB],
            kick: [0.0; MAX_BPB],
            prev_chroma: [0.0; 12],
            has_prev: false,
            offset: 0,
            confidence: 0.0,
            challenger: None,
            challenger_count: 0,
            beats_seen: 0,
            manual: false,
            decay: 0.88,
        }
    }

    pub fn beats_per_bar(&self) -> usize {
        self.bpb
    }

    pub fn reset(&mut self) {
        let m = self.manual;
        let o = self.offset;
        *self = Self::new(self.bpb as u8);
        if m {
            self.manual = true;
            self.offset = o;
        }
    }

    /// Force beat `index` to be a downbeat.
    pub fn set_downbeat(&mut self, index: i64, lock: bool) {
        self.offset = index.rem_euclid(self.bpb as i64) as usize;
        self.manual = lock;
        self.challenger = None;
        self.challenger_count = 0;
    }

    /// 0-based position of beat `index` in the bar.
    pub fn beat_in_bar(&self, index: i64) -> u8 {
        (index - self.offset as i64).rem_euclid(self.bpb as i64) as u8
    }

    /// Feed the features of beat `index`.
    /// * `chroma` – pitch-class profile of the interval *starting* at beat `index`
    /// * `snare`, `air`, `kick` – onset strengths at the beat position
    pub fn on_beat(&mut self, index: i64, chroma: &[f32; 12], snare: f32, air: f32, kick: f32) {
        let pos = index.rem_euclid(self.bpb as i64) as usize;
        let novelty = if self.has_prev {
            cosine_distance(chroma, &self.prev_chroma)
        } else {
            0.0
        };
        self.prev_chroma = *chroma;
        self.has_prev = true;
        let d = self.decay;
        self.harm[pos] = d * self.harm[pos] + novelty;
        self.snare[pos] = d * self.snare[pos] + snare;
        self.air[pos] = d * self.air[pos] + air;
        self.kick[pos] = d * self.kick[pos] + kick;
        self.beats_seen += 1;
        if self.manual || self.beats_seen < self.bpb as u32 * 2 {
            if !self.manual && self.beats_seen == self.bpb as u32 * 2 - 1 {
                self.offset = self.best().0;
            }
            return;
        }
        let (best, conf) = self.best();
        self.confidence += 0.25 * (conf - self.confidence);
        if best == self.offset {
            self.challenger = None;
            self.challenger_count = 0;
        } else if self.challenger == Some(best) {
            self.challenger_count += 1;
            if self.challenger_count >= 2 * self.bpb as u32 {
                self.offset = best;
                self.challenger = None;
                self.challenger_count = 0;
            }
        } else {
            self.challenger = Some(best);
            self.challenger_count = 1;
        }
    }

    fn best(&self) -> (usize, f32) {
        let n = self.bpb;
        let norm = |v: &[f32]| {
            let s: f32 = v[..n].iter().map(|x| x.abs()).sum::<f32>() + 1e-6;
            let mut o = [0.0f32; MAX_BPB];
            for i in 0..n {
                o[i] = v[i] / s;
            }
            o
        };
        let (h, s, a, k) = (
            norm(&self.harm),
            norm(&self.snare),
            norm(&self.air),
            norm(&self.kick),
        );
        let mut scores = [0.0f32; MAX_BPB];
        let inv_n = 1.0 / n as f32;
        for dpos in 0..n {
            let mut sc = 1.0 * h[dpos] + 0.5 * a[dpos] + 0.6 * (k[dpos] - inv_n);
            if n == 4 {
                let (s0, s1, s2, s3) = (
                    s[dpos],
                    s[(dpos + 1) % 4],
                    s[(dpos + 2) % 4],
                    s[(dpos + 3) % 4],
                );
                // Backbeat on 2 & 4 (both needed), or half-time snare on 3 alone;
                // a snare on the candidate downbeat itself is evidence against it.
                let backbeat = 2.0 * s1.min(s3) - s0;
                let halftime = 0.5 * (s2 - s1.max(s3)).max(0.0);
                sc += 0.8 * (backbeat + halftime);
            }
            scores[dpos] = sc;
        }
        let mut best = 0;
        for i in 1..n {
            if scores[i] > scores[best] {
                best = i;
            }
        }
        let mut second = f32::MIN;
        for (i, &v) in scores[..n].iter().enumerate() {
            if i != best && v > second {
                second = v;
            }
        }
        let conf = if n > 1 {
            ((scores[best] - second) / (scores[best].abs() + 1e-6)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        (best, conf)
    }
}

fn cosine_distance(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let (mut d, mut na, mut nb) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        d += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na < 1e-12 || nb < 1e-12 {
        return 0.0;
    }
    1.0 - d / (na.sqrt() * nb.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmonic_change_marks_downbeat() {
        let mut t = DownbeatTracker::new(4);
        let chords = [
            [
                1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0f32,
            ],
            [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        ];
        // Real downbeats at index ≡ 2 (mod 4).
        for i in 0..64i64 {
            let bar = (i - 2).div_euclid(4);
            t.on_beat(i, &chords[(bar.rem_euclid(2)) as usize], 0.0, 0.0, 1.0);
        }
        assert_eq!(t.offset, 2);
        assert_eq!(t.beat_in_bar(6), 0);
    }

    #[test]
    fn halftime_snare_on_three() {
        let mut t = DownbeatTracker::new(4);
        let c = [0.5f32; 12];
        for i in 0..64i64 {
            let pos = (i - 3).rem_euclid(4); // downbeat at index ≡ 3
            let snare = if pos == 2 { 1.0 } else { 0.0 };
            let kick = if pos == 0 { 1.0 } else { 0.1 };
            t.on_beat(i, &c, snare, 0.0, kick);
        }
        assert_eq!(t.offset, 3);
    }

    #[test]
    fn backbeat_marks_downbeat() {
        let mut t = DownbeatTracker::new(4);
        let c = [0.5f32; 12];
        for i in 0..64i64 {
            let pos = (i - 1).rem_euclid(4); // downbeat at index ≡ 1
            let snare = if pos == 1 || pos == 3 { 1.0 } else { 0.0 };
            t.on_beat(i, &c, snare, 0.0, 1.0);
        }
        assert_eq!(t.offset, 1);
    }
}
