//! Playing patterns against the clock: looks, cues, phrases and energy.
//!
//! A [`Look`] stacks patterns, each with its own level, colour and density
//! rule. A [`Cue`] names a look and says *when* it may take over: at once, on
//! the next beat or bar, or at the next phrase boundary. A [`CueList`] binds
//! cues to what the music does (a drop, a break, silence) and can step through
//! itself phrase by phrase, so the show follows the track structure without a
//! hand on the desk.
//!
//! The [`Player`] turns all of that, plus the clock position and an energy
//! value, into a [`Frame`]: element id to level and colour. The frame knows
//! nothing about DMX or OSC; [`crate::render`] turns it into either, from the
//! same stage model, which is how one chase drives video slices and lamps
//! together.
//!
//! Everything here is a pure function of its inputs. The same beat position,
//! energy and cue state always give the same frame, which is what makes it
//! testable without a clock, a club or Arena.

use crate::pattern::{ActiveElement, Pattern};
use crate::stage::{ElementId, StageMap};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// An RGB colour. Levels scale it; a fixture without colour channels takes
/// the level alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const WHITE: Rgb = Rgb(255, 255, 255);
}

impl Default for Rgb {
    fn default() -> Self {
        Rgb::WHITE
    }
}

/// How many of a step's targets are lit, as a function of energy.
///
/// At energy 0 the fraction `at_low` of the step's elements is on, at energy 1
/// the fraction `at_high`, linear in between. Which ones are on is chosen
/// evenly across the step in the group's order, and the choice only changes
/// when the count changes, so a steady energy never flickers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Density {
    pub at_low: f32,
    pub at_high: f32,
}

impl Density {
    pub fn fraction(&self, energy: f32) -> f32 {
        let e = energy.clamp(0.0, 1.0);
        (self.at_low + (self.at_high - self.at_low) * e).clamp(0.0, 1.0)
    }
}

/// One pattern inside a look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookLayer {
    pub pattern: String,
    #[serde(default = "one_f32")]
    pub level: f32,
    #[serde(default)]
    pub colour: Rgb,
    /// Leave empty for a layer that ignores energy.
    #[serde(default)]
    pub density: Option<Density>,
}

fn one_f32() -> f32 {
    1.0
}

impl LookLayer {
    pub fn new(pattern: impl Into<String>) -> Self {
        LookLayer {
            pattern: pattern.into(),
            level: 1.0,
            colour: Rgb::WHITE,
            density: None,
        }
    }
}

/// Several patterns at once: the state of the stage between two cues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub layers: Vec<LookLayer>,
}

/// When a cue may take over.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Go {
    Now,
    NextBeat,
    NextBar,
    /// At the next boundary of a phrase `bars` long, counted from bar 0.
    NextPhrase {
        bars: u32,
    },
}

impl Go {
    /// The beat position at which a cue called at `beats` takes over.
    pub fn at(&self, beats: f64, beats_per_bar: f64) -> f64 {
        let next = |len: f64| {
            if len <= 0.0 {
                return beats;
            }
            // A call that lands within a hair of a boundary takes that
            // boundary instead of waiting a whole unit: the press was meant
            // for it, and the clock is never exactly on a grid point.
            let eps = 1e-6;
            ((beats - eps) / len).floor() * len + len
        };
        match *self {
            Go::Now => beats,
            Go::NextBeat => next(1.0),
            Go::NextBar => next(beats_per_bar),
            Go::NextPhrase { bars } => next(bars.max(1) as f64 * beats_per_bar),
        }
    }
}

/// A look plus the moment it may take over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub id: String,
    pub name: String,
    pub look: String,
    pub go: Go,
}

/// What the music did, as far as cues care.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueEvent {
    Drop,
    Break,
    Silence,
    /// The end of a phrase while the list advances on its own.
    PhraseEnd,
}

/// The cues of one show and what fires them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CueList {
    pub cues: Vec<Cue>,
    /// Musical events that call a cue by id.
    #[serde(default)]
    pub on_event: BTreeMap<CueEvent, String>,
    /// Step to the next cue in the list every `bars` bars, wrapping at the
    /// end. Leave empty to advance only by hand or by event.
    #[serde(default)]
    pub advance_every_bars: Option<u32>,
}

impl CueList {
    pub fn cue(&self, id: &str) -> Option<&Cue> {
        self.cues.iter().find(|c| c.id == id)
    }
    fn index(&self, id: &str) -> Option<usize> {
        self.cues.iter().position(|c| c.id == id)
    }
}

/// Everything a stage show needs besides the stage itself: patterns, looks
/// and cues. Not to be confused with `sc_show::Show`, which binds cues to
/// tracks and phrases of the music.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StageShow {
    #[serde(default)]
    pub patterns: Vec<Pattern>,
    #[serde(default)]
    pub looks: Vec<Look>,
    #[serde(default)]
    pub cue_list: CueList,
}

impl StageShow {
    pub fn pattern(&self, id: &str) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }
    pub fn look(&self, id: &str) -> Option<&Look> {
        self.looks.iter().find(|l| l.id == id)
    }
}

/// The state of one element in a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub level: f32,
    pub colour: Rgb,
}

/// What the stage should show at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub cells: BTreeMap<ElementId, Cell>,
    /// The cue that produced it, if any.
    pub cue: Option<String>,
}

impl Frame {
    pub fn level(&self, id: &str) -> f32 {
        self.cells.get(id).map(|c| c.level).unwrap_or(0.0)
    }
    /// Highest level wins; on a tie the later layer's colour.
    fn merge(&mut self, id: &str, level: f32, colour: Rgb) {
        let e = self
            .cells
            .entry(id.to_string())
            .or_insert(Cell { level: 0.0, colour });
        if level >= e.level {
            e.level = level;
            e.colour = colour;
        }
    }
}

/// A cue change waiting for its moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub cue: String,
    pub at_beats: f64,
    /// The grid it waits for, to find its moment again when the clock jumps
    /// back.
    pub go: Go,
}

/// Plays a [`StageShow`] against the clock.
#[derive(Debug, Clone, Default)]
pub struct Player {
    pub show: StageShow,
    current: Option<String>,
    pending: Option<Pending>,
    /// Bar at which automatic advance last stepped, so it steps once per phrase.
    advanced_at_phrase: Option<i64>,
    /// Position of the last [`Self::advance`], to notice the clock going back.
    last_beats: Option<f64>,
}

impl Player {
    pub fn new(show: StageShow) -> Self {
        Player {
            show,
            ..Default::default()
        }
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }

    /// Call a cue. It takes over at the moment its [`Go`] names; a later call
    /// replaces a pending one, so the last press wins.
    pub fn go(&mut self, cue_id: &str, beats: f64, beats_per_bar: f64) -> bool {
        let Some(cue) = self.show.cue_list.cue(cue_id) else {
            return false;
        };
        self.pending = Some(Pending {
            cue: cue.id.clone(),
            at_beats: cue.go.at(beats, beats_per_bar),
            go: cue.go,
        });
        true
    }

    /// A musical event. Fires the cue bound to it, if one is.
    pub fn event(&mut self, ev: CueEvent, beats: f64, beats_per_bar: f64) -> bool {
        match self.show.cue_list.on_event.get(&ev).cloned() {
            Some(id) => self.go(&id, beats, beats_per_bar),
            None => false,
        }
    }

    /// Advance the cue state to `beats`: take over a due cue, and step the
    /// list at phrase boundaries when it advances on its own.
    pub fn advance(&mut self, beats: f64, beats_per_bar: f64) {
        // The clock went back: a restart at beat 0 after a stop and a tapped
        // tempo, or a moved downbeat. A waiting cue takes its grid point on
        // the new count; a jump of a phrase or more starts the phrase count
        // afresh, so the list does not wait for the phrase it had reached.
        if let Some(l) = self.last_beats
            && beats < l
        {
            if let Some(p) = &mut self.pending {
                p.at_beats = p.go.at(beats, beats_per_bar);
            }
            if let Some(bars) = self.show.cue_list.advance_every_bars
                && l - beats >= bars.max(1) as f64 * beats_per_bar
            {
                self.advanced_at_phrase = None;
            }
        }
        self.last_beats = Some(beats);
        if let Some(bars) = self.show.cue_list.advance_every_bars {
            let len = bars.max(1) as f64 * beats_per_bar;
            let phrase = (beats / len).floor() as i64;
            match self.advanced_at_phrase {
                None => self.advanced_at_phrase = Some(phrase),
                Some(p) if phrase > p => {
                    self.advanced_at_phrase = Some(phrase);
                    // A phrase-end binding takes precedence over plain stepping.
                    let next = match self.show.cue_list.on_event.get(&CueEvent::PhraseEnd) {
                        Some(id) => Some(id.clone()),
                        None => self.next_in_list(),
                    };
                    // An explicit call already waiting is not overruled.
                    if let (Some(id), None) = (next, &self.pending) {
                        self.pending = Some(Pending {
                            cue: id,
                            at_beats: phrase as f64 * len,
                            go: Go::NextPhrase { bars },
                        });
                    }
                }
                _ => {}
            }
        }
        if let Some(p) = &self.pending
            && beats >= p.at_beats
        {
            self.current = Some(p.cue.clone());
            self.pending = None;
        }
    }

    fn next_in_list(&self) -> Option<String> {
        let list = &self.show.cue_list;
        if list.cues.is_empty() {
            return None;
        }
        let i = self
            .current
            .as_deref()
            .and_then(|c| list.index(c))
            .map(|i| (i + 1) % list.cues.len())
            .unwrap_or(0);
        Some(list.cues[i].id.clone())
    }

    /// The frame at `beats`, with tempo `bpm` (for per-element lead) and
    /// `energy` in 0..1. Call [`Self::advance`] first to move the cue state.
    pub fn frame(
        &self,
        beats: f64,
        beats_per_bar: f64,
        bpm: f64,
        energy: f32,
        map: &StageMap,
    ) -> Frame {
        let mut frame = Frame {
            cue: self.current.clone(),
            ..Default::default()
        };
        let Some(look) = self
            .current
            .as_deref()
            .and_then(|c| self.show.cue_list.cue(c))
            .and_then(|c| self.show.look(&c.look))
        else {
            return frame;
        };
        for layer in &look.layers {
            let Some(p) = self.show.pattern(&layer.pattern) else {
                continue;
            };
            let mut lit = layer_at(p, beats, beats_per_bar, bpm, map);
            // A density rule thins this layer before it is merged, so it can
            // only leave out its own elements, never take back what another
            // layer lit.
            if let Some(d) = layer.density {
                let keep = keep_evenly(lit.len(), d.fraction(energy));
                lit = lit
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| keep.contains(i))
                    .map(|(_, a)| a)
                    .collect();
            }
            for a in lit {
                frame.merge(&a.id, a.level * layer.level, layer.colour);
            }
        }
        frame
    }
}

/// The elements a pattern lights at `beats`, each evaluated at its own time.
///
/// Elements with different leads see different steps: an element with a
/// 20 ms lead shows now what the grid reaches 20 ms from now, so it arrives in
/// the room on time.
fn layer_at(
    p: &Pattern,
    beats: f64,
    beats_per_bar: f64,
    bpm: f64,
    map: &StageMap,
) -> Vec<ActiveElement> {
    let beats_per_ms = bpm.max(0.0) / 60_000.0;
    // Every lead this pattern can produce, from every step.
    let mut leads: Vec<f64> = Vec::new();
    for i in 0..p.len() {
        for a in p.resolve(i, map) {
            if !leads.iter().any(|l| (l - a.lead_ms).abs() < 1e-9) {
                leads.push(a.lead_ms);
            }
        }
    }
    let mut out = Vec::new();
    for lead in leads {
        let Some(step) = p.step_at(beats + lead * beats_per_ms, beats_per_bar) else {
            continue;
        };
        for a in p.resolve(step, map) {
            if (a.lead_ms - lead).abs() < 1e-9 {
                out.push(a);
            }
        }
    }
    out
}

/// Indices of `k = ceil(n * fraction)` items spread evenly over `0..n`.
pub fn keep_evenly(n: usize, fraction: f32) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let k = ((n as f32 * fraction.clamp(0.0, 1.0)).ceil() as usize).min(n);
    (0..k).map(|i| i * n / k.max(1)).collect()
}
