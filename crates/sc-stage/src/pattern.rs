//! Step patterns in musical time.
//!
//! A pattern is a list of steps, each saying which parts of the stage are on
//! and how strongly. Steps are counted in beats, bars or subdivisions, never in
//! milliseconds: a chase written in musical time survives a pitch fade and a
//! tempo change, which is the whole reason SYNC CORE holds the clock.
//!
//! The pattern says *what*. Turning a step into OSC, DMX or a plugin parameter
//! is the output side's job, and the patterns here carry no addresses.

use crate::stage::{ElementId, Group, StageMap};
use serde::{Deserialize, Serialize};

/// How long one step lasts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", rename_all = "snake_case")]
pub enum StepUnit {
    Bar {
        count: f64,
    },
    Beat {
        count: f64,
    },
    /// `per_beat` = 2 for eighths, 4 for sixteenths, 3 for triplets.
    Subdivision {
        per_beat: f64,
    },
}

impl StepUnit {
    /// Length of one step in beats.
    pub fn beats(&self, beats_per_bar: f64) -> f64 {
        match *self {
            StepUnit::Bar { count } => count * beats_per_bar,
            StepUnit::Beat { count } => count,
            StepUnit::Subdivision { per_beat } => {
                if per_beat <= 0.0 {
                    1.0
                } else {
                    1.0 / per_beat
                }
            }
        }
    }
}

/// What a step points at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum Target {
    Element { id: ElementId },
    Group { name: String },
}

/// One step: the parts of the stage that are on, and at which level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    #[serde(default)]
    pub targets: Vec<Target>,
    /// 0.0 to 1.0. Lets a pattern accent without a second pattern.
    #[serde(default = "full")]
    pub level: f32,
}

fn full() -> f32 {
    1.0
}

impl Step {
    pub fn on(targets: Vec<Target>) -> Self {
        Step {
            targets,
            level: 1.0,
        }
    }
    pub fn element(id: impl Into<String>) -> Self {
        Step::on(vec![Target::Element { id: id.into() }])
    }
    pub fn blank() -> Self {
        Step {
            targets: Vec::new(),
            level: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    /// Runs to the end and back without repeating the end points.
    PingPong,
}

/// A chase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: String,
    pub name: String,
    pub step_unit: StepUnit,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub direction: Direction,
    /// Live multiplier on the step rate. 2.0 runs twice as fast, 0.5 half.
    #[serde(default = "one")]
    pub speed: f64,
    /// Live offset of the whole pattern in ms. Positive delays, negative leads.
    #[serde(default)]
    pub delay_ms: f64,
}

fn one() -> f64 {
    1.0
}

/// One element that is on, with its level and the time correction to apply.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveElement {
    pub id: ElementId,
    pub level: f32,
    /// How much earlier than the grid this element's step has to leave: its
    /// own signal-chain latency, minus the pattern's delay. A slow output gets
    /// a positive lead; a delayed pattern a negative one, so it fires late.
    pub lead_ms: f64,
}

impl Pattern {
    pub fn new(id: impl Into<String>, name: impl Into<String>, step_unit: StepUnit) -> Self {
        Pattern {
            id: id.into(),
            name: name.into(),
            step_unit,
            steps: Vec::new(),
            direction: Direction::Forward,
            speed: 1.0,
            delay_ms: 0.0,
        }
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Which step is due at this position on the musical grid.
    ///
    /// `beats` counts beats from the start of the show (fractional, as the
    /// clock reports it); `beats_per_bar` is usually 4.
    pub fn step_at(&self, beats: f64, beats_per_bar: f64) -> Option<usize> {
        if self.steps.is_empty() {
            return None;
        }
        let per_step = self.step_unit.beats(beats_per_bar) / self.speed.max(1e-9);
        if per_step <= 0.0 {
            return None;
        }
        let raw = (beats / per_step).floor();
        let n = self.steps.len() as f64;
        let idx = match self.direction {
            Direction::Forward => raw.rem_euclid(n),
            Direction::Backward => n - 1.0 - raw.rem_euclid(n),
            Direction::PingPong => {
                let span = (2.0 * n - 2.0).max(1.0);
                let p = raw.rem_euclid(span);
                if p < n { p } else { span - p }
            }
        };
        Some(idx as usize)
    }

    /// The elements a step turns on, resolved against the current rig.
    ///
    /// Groups resolve through their selector, so a pattern written before the
    /// rig was rebuilt still lands on the right places.
    pub fn resolve(&self, step: usize, map: &StageMap) -> Vec<ActiveElement> {
        let Some(s) = self.steps.get(step) else {
            return Vec::new();
        };
        let mut out: Vec<ActiveElement> = Vec::new();
        for t in &s.targets {
            match t {
                Target::Element { id } => {
                    if let Some(e) = map.element(id).filter(|e| e.enabled) {
                        push_once(
                            &mut out,
                            e.id.clone(),
                            s.level,
                            e.latency_ms - self.delay_ms,
                        );
                    }
                }
                Target::Group { name } => {
                    for e in map.members_of(name) {
                        push_once(
                            &mut out,
                            e.id.clone(),
                            s.level,
                            e.latency_ms - self.delay_ms,
                        );
                    }
                }
            }
        }
        out
    }

    /// What is on right now.
    pub fn active(&self, beats: f64, beats_per_bar: f64, map: &StageMap) -> Vec<ActiveElement> {
        match self.step_at(beats, beats_per_bar) {
            Some(i) => self.resolve(i, map),
            None => Vec::new(),
        }
    }

    // ---- generators ----------------------------------------------------
    // The quickest way to a usable chase: pick a group, pick a shape. Each
    // generator reads the group's current members, so the result fits the rig
    // that is standing tonight.

    /// One member per step, in the group's order. Wraps by itself for a cyclic
    /// group such as the 360° pillar.
    pub fn sweep(id: &str, group: &Group, map: &StageMap, step_unit: StepUnit) -> Self {
        let mut p = Pattern::new(id, format!("Sweep {}", group.name), step_unit);
        p.steps = map
            .members(group)
            .into_iter()
            .map(|e| Step::element(e.id.clone()))
            .collect();
        p
    }

    /// Every member on, then every member off: the plainest beat pulse.
    pub fn pulse(id: &str, group_name: &str, step_unit: StepUnit) -> Self {
        let mut p = Pattern::new(id, format!("Pulse {group_name}"), step_unit);
        p.steps = vec![
            Step::on(vec![Target::Group {
                name: group_name.to_string(),
            }]),
            Step::blank(),
        ];
        p
    }

    /// Members in the group's order, but every other one, then the rest: a
    /// two-phase flicker across the stage.
    pub fn alternate(id: &str, group: &Group, map: &StageMap, step_unit: StepUnit) -> Self {
        let members = map.members(group);
        let mut p = Pattern::new(id, format!("Alternate {}", group.name), step_unit);
        let even: Vec<Target> = members
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 2 == 0)
            .map(|(_, e)| Target::Element { id: e.id.clone() })
            .collect();
        let odd: Vec<Target> = members
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 2 == 1)
            .map(|(_, e)| Target::Element { id: e.id.clone() })
            .collect();
        p.steps = vec![Step::on(even), Step::on(odd)];
        p
    }

    /// A sweep that runs out and back, for symmetric rigs.
    pub fn mirror(id: &str, group: &Group, map: &StageMap, step_unit: StepUnit) -> Self {
        let mut p = Pattern::sweep(id, group, map, step_unit);
        p.name = format!("Mirror {}", group.name);
        p.direction = Direction::PingPong;
        p
    }
}

fn push_once(out: &mut Vec<ActiveElement>, id: ElementId, level: f32, lead_ms: f64) {
    // A slice can be hit by an element target and a group target in the same
    // step; the louder level wins and it is only sent once.
    if let Some(e) = out.iter_mut().find(|e| e.id == id) {
        e.level = e.level.max(level);
        return;
    }
    out.push(ActiveElement { id, level, lead_ms });
}
