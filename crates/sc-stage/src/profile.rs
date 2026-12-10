//! Saving a stage setup so an event series can reuse it.
//!
//! Resolume gives every screen and slice a fresh `uniqueId` when the rig is
//! rebuilt, so a saved setup cannot be keyed on ids alone. A profile therefore
//! stores what a human would recognise: the screen a slice sat on, or its
//! label. On load it reattaches by id first, then by label, then by screen
//! name, which is what makes the same profile usable at every date of a series
//! even though the Advanced Output was built from scratch each time.
//!
//! Lamps are not in Resolume's file at all, so the profile *owns* them: their
//! positions and DMX patch live here and are added to the map on load.
//!
//! Matching is deliberately conservative. Nothing is guessed across unrelated
//! events, and whatever cannot be matched is reported rather than silently
//! dropped, because a chase that lands on the wrong wall is worse than one
//! that is obviously missing.

use crate::pattern::Pattern;
use crate::room::{Placement, Room};
use crate::stage::{Element, ElementId, Group, StageMap};
use serde::{Deserialize, Serialize};

/// How a stored placement finds its element again after a rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "match", rename_all = "snake_case")]
pub enum ElementKey {
    /// Exactly this element. Only survives while the rig stands.
    Id { id: ElementId },
    /// The element with this label, e.g. `links / Slice 1`.
    Label { label: String },
    /// The single slice on the screen with this name. Ignored when the screen
    /// carries several slices, because then it is ambiguous.
    Screen { name: String },
}

/// One stored placement, with the element's own signal-chain latency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedElement {
    pub key: ElementKey,
    pub placement: Placement,
    #[serde(default)]
    pub latency_ms: f64,
}

/// A saved stage setup: room, placements, groups, patterns and the lamps.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StageProfile {
    pub name: String,
    /// Event series this belongs to, e.g. a recurring night. Free text; it is
    /// a label for the user, nothing matches on it.
    #[serde(default)]
    pub series: Option<String>,
    #[serde(default)]
    pub room: Option<Room>,
    #[serde(default)]
    pub placements: Vec<PlacedElement>,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
    /// Lamps, which Resolume knows nothing about.
    #[serde(default)]
    pub fixtures: Vec<Element>,
}

/// What [`StageProfile::apply`] did, so the UI can say what is missing instead
/// of quietly running a half-placed stage.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ApplyReport {
    /// Placements that found their element.
    pub placed: Vec<ElementId>,
    /// Stored placements whose element is not in this rig.
    pub unmatched: Vec<ElementKey>,
    /// Elements in this rig that the profile says nothing about.
    pub left_unplaced: Vec<ElementId>,
    pub fixtures_added: usize,
    pub groups_added: usize,
    #[serde(default)]
    pub patterns_added: usize,
}

impl ApplyReport {
    pub fn is_complete(&self) -> bool {
        self.unmatched.is_empty() && self.left_unplaced.is_empty()
    }
}

impl StageProfile {
    /// Take everything worth keeping out of the current map.
    ///
    /// Slices are stored by screen name when that screen has exactly one
    /// slice, which is the usual club layout and the key that survives a
    /// rebuild; by label otherwise.
    pub fn capture(name: impl Into<String>, map: &StageMap) -> Self {
        let mut placements = Vec::new();
        let mut fixtures = Vec::new();
        for e in &map.elements {
            match e.screen_name() {
                Some(screen) => {
                    let one_slice = map
                        .elements
                        .iter()
                        .filter(|o| o.screen_name() == Some(screen))
                        .count()
                        == 1;
                    if !e.placement.is_placed() && e.latency_ms == 0.0 {
                        continue;
                    }
                    placements.push(PlacedElement {
                        key: if one_slice {
                            ElementKey::Screen {
                                name: screen.to_string(),
                            }
                        } else {
                            ElementKey::Label {
                                label: e.label.clone(),
                            }
                        },
                        placement: e.placement,
                        latency_ms: e.latency_ms,
                    });
                }
                // A lamp: the profile owns it outright.
                None => fixtures.push(e.clone()),
            }
        }
        StageProfile {
            name: name.into(),
            series: None,
            room: map.room,
            placements,
            groups: map.groups.clone(),
            patterns: map.patterns.clone(),
            fixtures,
        }
    }

    pub fn for_series(mut self, series: impl Into<String>) -> Self {
        self.series = Some(series.into());
        self
    }

    /// Apply the profile to the rig standing now.
    ///
    /// Adds the room, the lamps and any group the map does not already have,
    /// and reattaches placements by id, then label, then screen name.
    pub fn apply(&self, map: &mut StageMap) -> ApplyReport {
        let mut report = ApplyReport::default();
        if self.room.is_some() {
            map.room = self.room;
        }

        for f in &self.fixtures {
            if map.element(&f.id).is_none() {
                map.elements.push(f.clone());
                report.fixtures_added += 1;
            }
        }

        for p in &self.placements {
            match self.find(map, &p.key) {
                Some(id) => {
                    if let Some(e) = map.elements.iter_mut().find(|e| e.id == id) {
                        e.placement = p.placement;
                        e.latency_ms = p.latency_ms;
                    }
                    report.placed.push(id);
                }
                None => report.unmatched.push(p.key.clone()),
            }
        }

        for g in &self.groups {
            if map.group(&g.name).is_none() {
                map.groups.push(g.clone());
                report.groups_added += 1;
            }
        }

        for p in &self.patterns {
            if !map.patterns.iter().any(|q| q.id == p.id) {
                map.patterns.push(p.clone());
                report.patterns_added += 1;
            }
        }

        report.left_unplaced = map.unplaced().into_iter().map(|e| e.id.clone()).collect();
        report
    }

    fn find(&self, map: &StageMap, key: &ElementKey) -> Option<ElementId> {
        match key {
            ElementKey::Id { id } => map.element(id).map(|e| e.id.clone()),
            ElementKey::Label { label } => map
                .elements
                .iter()
                .find(|e| &e.label == label)
                .map(|e| e.id.clone()),
            ElementKey::Screen { name } => {
                let mut hits = map
                    .elements
                    .iter()
                    .filter(|e| e.screen_name() == Some(name.as_str()));
                let first = hits.next()?;
                // Ambiguous when the screen now carries more than one slice.
                match hits.next() {
                    Some(_) => None,
                    None => Some(first.id.clone()),
                }
            }
        }
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }
}
