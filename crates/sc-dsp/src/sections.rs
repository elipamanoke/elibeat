//! Song-structure events: silence, breaks (kick removed) and drops (kick back).
//!
//! Dance music structure is dominated by the presence or absence of the kick
//! drum, so the detector is driven by the classified kick onsets plus the
//! RMS level:
//!
//! * `Silence`  – RMS below `silence_db` for `silence_hold_s`.
//! * `Break`    – signal present but no kick for `break_min_bars` bars.
//! * `Drop`     – reported when kicks return (≥ 2 kicks within one bar) after a
//!   break that lasted at least one bar.

use sc_types::{MusicalEvent, SectionState};

pub struct SectionDetector {
    pub state: SectionState,
    silence_db: f32,
    silence_hold: i64,
    break_bars: f64,
    quiet_frames: i64,
    loud_frames: i64,
    last_kicks: [i64; 4],
    frame: i64,
    break_start: i64,
    fr: f64,
}

impl SectionDetector {
    pub fn new(frames_per_sec: f64, silence_db: f32, silence_hold_s: f64, break_bars: f64) -> Self {
        Self {
            state: SectionState::Silence,
            silence_db,
            silence_hold: (silence_hold_s * frames_per_sec) as i64,
            break_bars,
            quiet_frames: 0,
            loud_frames: 0,
            last_kicks: [i64::MIN / 2; 4],
            frame: 0,
            break_start: 0,
            fr: frames_per_sec,
        }
    }

    fn kicks_within(&self, frames: i64) -> usize {
        self.last_kicks
            .iter()
            .filter(|&&k| self.frame - k <= frames)
            .count()
    }

    /// Advance one frame. `bar_frames` is the current bar length in frames, if known.
    pub fn on_frame(
        &mut self,
        rms_db: f32,
        kick: bool,
        bar_frames: Option<f64>,
    ) -> Option<MusicalEvent> {
        self.frame += 1;
        if kick {
            self.last_kicks.rotate_right(1);
            self.last_kicks[0] = self.frame;
        }
        let bar = bar_frames.unwrap_or(2.0 * self.fr);
        if rms_db < self.silence_db {
            self.quiet_frames += 1;
            self.loud_frames = 0;
            if self.state != SectionState::Silence && self.quiet_frames >= self.silence_hold {
                self.state = SectionState::Silence;
                return Some(MusicalEvent::SilenceStart);
            }
            return None;
        }
        self.quiet_frames = 0;
        self.loud_frames += 1;
        match self.state {
            SectionState::Silence => {
                if self.loud_frames >= (0.1 * self.fr) as i64 {
                    self.state = SectionState::Groove;
                    self.last_kicks = [self.frame; 4]; // grace period after silence
                    return Some(MusicalEvent::SilenceEnd);
                }
            }
            SectionState::Groove => {
                let since_kick = self.frame - self.last_kicks[0];
                if since_kick as f64 > self.break_bars * bar + bar / 8.0 {
                    self.state = SectionState::Break;
                    self.break_start = self.frame;
                    return Some(MusicalEvent::BreakStart);
                }
            }
            SectionState::Break => {
                if self.kicks_within(bar as i64) >= 2 {
                    let lasted = (self.frame - self.break_start) as f64;
                    self.state = SectionState::Groove;
                    if lasted >= bar {
                        return Some(MusicalEvent::Drop);
                    }
                }
            }
        }
        None
    }
}
