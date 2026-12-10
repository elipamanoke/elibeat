//! The stage map: what a pattern can address, and the names that outlive an event.
//!
//! A slice is a place on the stage, and so is a lighting fixture. Both become
//! an [`Element`] with a position, so one pattern ("sweep left to right over
//! two bars") can drive video and light as a single gesture instead of two
//! systems that happen to share a tempo.
//!
//! Slice ids change whenever the rig is rebuilt, which at a club is every
//! event. Groups therefore do not store a fixed member list: a [`Selector`]
//! re-resolves membership against the current map, so "linke Wand" keeps
//! meaning the left wall after the Advanced Output was rebuilt from scratch.

use crate::advanced_output::AdvancedOutput;
use crate::model::{Rect, Slice};
use serde::{Deserialize, Serialize};

/// Stable handle for one addressable place on stage.
pub type ElementId = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElementKind {
    /// A Resolume Advanced Output slice.
    VideoSlice {
        screen_name: String,
        /// False for virtual, Syphon and NDI screens: they feed other software,
        /// not the room.
        physical: bool,
        warped: bool,
    },
    /// A lighting fixture, placed by hand in the stage map or imported from a
    /// rig export. DMX address kept so an output can drive it directly.
    Fixture {
        universe: u16,
        /// 1-based start address.
        address: u16,
        channels: u16,
    },
}

/// One addressable place on stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: ElementId,
    /// What to show in the UI, e.g. `links / Slice 1`.
    pub label: String,
    pub kind: ElementKind,
    /// Position in stage space. For slices this is the composition canvas
    /// region; fixtures are placed in the same coordinates so both can be
    /// swept together.
    pub bounds: Rect,
    /// Signal-chain delay of this element in ms. An LED processor and a
    /// projector do not arrive together, so a step aimed at this element is
    /// fired earlier by this much to make a sweep look straight in the room.
    #[serde(default)]
    pub latency_ms: f64,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl Element {
    fn from_slice(s: &Slice) -> Self {
        let physical = true; // refined by the caller, which knows the screen's output
        Element {
            id: s.unique_id.clone(),
            label: format!("{} / {}", s.screen_name, s.name),
            kind: ElementKind::VideoSlice {
                screen_name: s.screen_name.clone(),
                physical,
                warped: s.is_warped(),
            },
            bounds: s.canvas_bounds(),
            latency_ms: 0.0,
            enabled: s.enabled,
        }
    }

    pub fn is_physical(&self) -> bool {
        match &self.kind {
            ElementKind::VideoSlice { physical, .. } => *physical,
            ElementKind::Fixture { .. } => true,
        }
    }

    pub fn screen_name(&self) -> Option<&str> {
        match &self.kind {
            ElementKind::VideoSlice { screen_name, .. } => Some(screen_name),
            ElementKind::Fixture { .. } => None,
        }
    }
}

/// How a group picks its members. Re-resolved after every reload, so a rebuilt
/// rig does not need re-assigning by hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Selector {
    /// Every element whose screen is named exactly this.
    ScreenName {
        name: String,
    },
    /// Every element whose label contains this (case-insensitive).
    LabelContains {
        text: String,
    },
    /// Every element whose **centre** sits in this stage region. Survives
    /// renaming, and neighbouring regions stay exclusive: a wall that pokes a
    /// little into the next third is not claimed by it.
    Region {
        rect: Rect,
    },
    /// Every element whose bounds touch this region at all. Greedy on purpose,
    /// for "everything near the DJ booth" rather than for naming a wall.
    RegionOverlap {
        rect: Rect,
    },
    /// Explicit ids. Breaks when the rig is rebuilt; use for one-off looks.
    Ids {
        ids: Vec<ElementId>,
    },
    /// Everything that reaches the room (no virtual, Syphon or NDI screens).
    Physical,
    Any,
}

impl Selector {
    pub fn matches(&self, e: &Element) -> bool {
        match self {
            Selector::ScreenName { name } => e.screen_name() == Some(name.as_str()),
            Selector::LabelContains { text } => {
                e.label.to_lowercase().contains(&text.to_lowercase())
            }
            Selector::Region { rect } => rect.contains(e.bounds.center()),
            Selector::RegionOverlap { rect } => e.bounds.overlaps(rect),
            Selector::Ids { ids } => ids.contains(&e.id),
            Selector::Physical => e.is_physical(),
            Selector::Any => true,
        }
    }
}

/// The order a sweep walks a group in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupOrder {
    #[default]
    LeftToRight,
    RightToLeft,
    TopToBottom,
    BottomToTop,
    /// Keep the order the Advanced Output file lists them in.
    FileOrder,
}

/// A named part of the stage: "linke Wand", "Säule", "Boden".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub selector: Selector,
    #[serde(default)]
    pub order: GroupOrder,
    /// True when the group closes on itself, like the 360° pillar: a sweep
    /// wraps from the last member back to the first with no gap.
    #[serde(default)]
    pub cyclic: bool,
}

impl Group {
    pub fn new(name: impl Into<String>, selector: Selector) -> Self {
        Group {
            name: name.into(),
            selector,
            order: GroupOrder::default(),
            cyclic: false,
        }
    }
    pub fn ordered(mut self, order: GroupOrder) -> Self {
        self.order = order;
        self
    }
    pub fn cyclic(mut self) -> Self {
        self.cyclic = true;
        self
    }
}

/// Slices (and fixtures) of the current rig, plus the groups over them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct StageMap {
    /// Composition canvas the slice coordinates live in.
    pub canvas: Option<(f64, f64)>,
    pub elements: Vec<Element>,
    pub groups: Vec<Group>,
    /// Name of the Advanced Output preset this was read from, for the UI.
    pub source: Option<String>,
}

impl StageMap {
    /// Build the map from a parsed Advanced Output file.
    pub fn from_advanced_output(ao: &AdvancedOutput) -> Self {
        let mut elements = Vec::new();
        for screen in &ao.screens {
            let physical = screen.output.as_ref().is_some_and(|o| o.kind.is_physical());
            for s in &screen.slices {
                let mut e = Element::from_slice(s);
                if let ElementKind::VideoSlice { physical: p, .. } = &mut e.kind {
                    *p = physical;
                }
                elements.push(e);
            }
        }
        StageMap {
            canvas: ao.canvas,
            elements,
            groups: Vec::new(),
            source: ao.preset_name.clone(),
        }
    }

    pub fn element(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    pub fn group(&self, name: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.name == name)
    }

    /// Members of a group, in the group's own order.
    pub fn members(&self, group: &Group) -> Vec<&Element> {
        let mut m: Vec<&Element> = self
            .elements
            .iter()
            .filter(|e| e.enabled && group.selector.matches(e))
            .collect();
        match group.order {
            GroupOrder::FileOrder => {}
            GroupOrder::LeftToRight => {
                m.sort_by(|a, b| cmp(a.bounds.center().x, b.bounds.center().x))
            }
            GroupOrder::RightToLeft => {
                m.sort_by(|a, b| cmp(b.bounds.center().x, a.bounds.center().x))
            }
            GroupOrder::TopToBottom => {
                m.sort_by(|a, b| cmp(a.bounds.center().y, b.bounds.center().y))
            }
            GroupOrder::BottomToTop => {
                m.sort_by(|a, b| cmp(b.bounds.center().y, a.bounds.center().y))
            }
        }
        m
    }

    pub fn members_of(&self, group_name: &str) -> Vec<&Element> {
        match self.group(group_name) {
            Some(g) => self.members(g),
            None => Vec::new(),
        }
    }

    /// Groups that can be offered the moment a new rig is loaded, so the whole
    /// stage is usable without anyone clicking first:
    ///
    /// * `Bühne` – everything that reaches the room
    /// * one group per screen, by its Advanced Output name
    /// * `links` / `mitte` / `rechts` – thirds of the canvas, for rigs whose
    ///   screens are not named helpfully
    ///
    /// Names already taken by a screen are not duplicated.
    pub fn auto_groups(&self) -> Vec<Group> {
        let mut out =
            vec![Group::new("Bühne", Selector::Physical).ordered(GroupOrder::LeftToRight)];
        let mut seen: Vec<String> = Vec::new();
        for e in self.elements.iter().filter(|e| e.is_physical()) {
            let Some(screen) = e.screen_name() else {
                continue;
            };
            if seen.iter().any(|s| s == screen) {
                continue;
            }
            seen.push(screen.to_string());
            out.push(Group::new(
                screen.to_string(),
                Selector::ScreenName {
                    name: screen.to_string(),
                },
            ));
        }
        if let Some((w, h)) = self.canvas {
            for (i, name) in ["links", "mitte", "rechts"].iter().enumerate() {
                if seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                    continue;
                }
                let third = w / 3.0;
                out.push(Group::new(
                    name.to_string(),
                    Selector::Region {
                        rect: Rect {
                            x: third * i as f64,
                            y: 0.0,
                            w: third,
                            h,
                        },
                    },
                ));
            }
        }
        out
    }

    /// Fill in [`Self::groups`] with [`Self::auto_groups`], keeping any group
    /// the user already named.
    pub fn apply_auto_groups(&mut self) {
        for g in self.auto_groups() {
            if self.group(&g.name).is_none() {
                self.groups.push(g);
            }
        }
    }
}

fn cmp(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}
