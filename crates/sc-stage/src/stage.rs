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
use crate::room::{FixtureLine, Placement, Room, Vec3};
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
    /// A lighting fixture: placed by hand, imported from a rig export, or read
    /// from a Resolume Lumiverse. The DMX address is kept so an output can
    /// drive it directly.
    Fixture {
        universe: u16,
        /// 1-based start address.
        address: u16,
        channels: u16,
        /// Pixel block when the fixture is pixel-mapped in Resolume.
        #[serde(default)]
        pixels: Option<(u32, u32)>,
        /// Colour format of those pixels, e.g. `rgb`.
        #[serde(default)]
        color_format: Option<String>,
    },
}

/// One addressable place on stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: ElementId,
    /// What to show in the UI, e.g. `links / Slice 1`.
    pub label: String,
    pub kind: ElementKind,
    /// The slice's region of the composition canvas, in pixels. Says which
    /// pixels it shows, not where it hangs; empty for a fixture.
    pub bounds: Rect,
    /// Where it is in the room, in metres. Orderings prefer this over
    /// [`Self::bounds`] whenever it is set.
    #[serde(default)]
    pub placement: Placement,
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
            placement: Placement::Unplaced,
            latency_ms: 0.0,
            enabled: s.enabled,
        }
    }

    /// A lamp at a point in the room.
    pub fn fixture(
        id: impl Into<String>,
        label: impl Into<String>,
        at: Vec3,
        universe: u16,
        address: u16,
        channels: u16,
    ) -> Self {
        Element {
            id: id.into(),
            label: label.into(),
            kind: ElementKind::Fixture {
                universe,
                address,
                channels,
                pixels: None,
                color_format: None,
            },
            bounds: Rect::default(),
            placement: Placement::Point { at },
            latency_ms: 0.0,
            enabled: true,
        }
    }

    /// A fixture read from a Resolume Lumiverse. It keeps the canvas region it
    /// samples, so the stage map can show where its colours come from, and the
    /// DMX address Resolume will send it on.
    fn from_dmx_slice(lumiverse: &str, base_universe: u16, s: &crate::model::DmxSlice) -> Self {
        let (offset, address) = s.universe_offset_and_address();
        let px = s.pixels.as_ref();
        Element {
            id: s.unique_id.clone(),
            label: format!("{} / {}", lumiverse, s.name),
            kind: ElementKind::Fixture {
                universe: base_universe.saturating_add(offset),
                address,
                channels: s.channels().min(u16::MAX as u32) as u16,
                pixels: px.map(|p| (p.width, p.height)),
                color_format: px.map(|p| p.color_format.clone()),
            },
            bounds: s.canvas_bounds(),
            placement: Placement::Unplaced,
            latency_ms: 0.0,
            enabled: s.enabled,
        }
    }

    /// Mid-point in the room, if it has been placed.
    pub fn room_center(&self) -> Option<Vec3> {
        self.placement.center()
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
///
/// The first four use room coordinates where an element is placed and fall
/// back to its canvas region otherwise, so a group of slices works before
/// anyone has measured the room and a mixed group of slices and lamps works
/// after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupOrder {
    /// Across the room: `x` ascending.
    #[default]
    LeftToRight,
    RightToLeft,
    /// Height: top first. Canvas fallback reads the picture top down.
    TopToBottom,
    BottomToTop,
    /// Into the depth of the room: stage end first. Room placement only.
    FrontToBack,
    BackToFront,
    /// Around the group's own centre, counted from the stage direction. This
    /// is what a pillar or a ring of lamps needs; combine with
    /// [`Group::cyclic`] so a sweep closes without a gap.
    Around,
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
    /// The venue, measured once. Without it, orderings fall back to canvas
    /// coordinates and lamps cannot be placed.
    #[serde(default)]
    pub room: Option<Room>,
    pub elements: Vec<Element>,
    pub groups: Vec<Group>,
    /// Chases written for this setup. They belong to the rig rather than to a
    /// single night, which is why they travel with it into a profile.
    #[serde(default)]
    pub patterns: Vec<crate::pattern::Pattern>,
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
        // Lumiverse fixtures: lamps Resolume drives from pixels of the canvas.
        for d in &ao.dmx_screens {
            let base = d.output.as_ref().and_then(|o| o.universe).unwrap_or(0);
            for s in &d.slices {
                elements.push(Element::from_dmx_slice(&d.name, base, s));
            }
        }
        StageMap {
            canvas: ao.canvas,
            room: None,
            elements,
            groups: Vec::new(),
            patterns: Vec::new(),
            source: ao.preset_name.clone(),
        }
    }

    /// Add a row of lamps, placed and patched in one go. Ids are
    /// `<line name>#<n>`, so re-adding the same line replaces nothing and
    /// stays recognisable in a profile.
    pub fn add_fixture_line(&mut self, line: &FixtureLine) -> Vec<ElementId> {
        let mut ids = Vec::new();
        for (i, (at, universe, address)) in line.positions().into_iter().enumerate() {
            let id = format!("{}#{}", line.name, i + 1);
            let label = format!("{} {}", line.name, i + 1);
            self.elements.push(Element::fixture(
                id.clone(),
                label,
                at,
                universe,
                address,
                line.channels,
            ));
            ids.push(id);
        }
        ids
    }

    /// Put an element somewhere in the room. For a slice this is the step that
    /// turns "which pixels" into "which wall", including the height of its
    /// lower and upper edge.
    pub fn place(&mut self, id: &str, placement: Placement) -> bool {
        match self.elements.iter_mut().find(|e| e.id == id) {
            Some(e) => {
                e.placement = placement;
                true
            }
            None => false,
        }
    }

    /// Elements that have no place in the room yet. The UI's to-do list.
    pub fn unplaced(&self) -> Vec<&Element> {
        self.elements
            .iter()
            .filter(|e| !e.placement.is_placed())
            .collect()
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
            GroupOrder::LeftToRight => m.sort_by(|a, b| cmp(across(a), across(b))),
            GroupOrder::RightToLeft => m.sort_by(|a, b| cmp(across(b), across(a))),
            // Room height counts upwards, canvas y downwards, so "top first"
            // is descending z but ascending canvas y.
            GroupOrder::TopToBottom => m.sort_by(|a, b| cmp(height_desc(a), height_desc(b))),
            GroupOrder::BottomToTop => m.sort_by(|a, b| cmp(height_desc(b), height_desc(a))),
            GroupOrder::FrontToBack => m.sort_by(|a, b| cmp(depth(a), depth(b))),
            GroupOrder::BackToFront => m.sort_by(|a, b| cmp(depth(b), depth(a))),
            GroupOrder::Around => {
                let (cx, cy) = centroid(&m);
                m.sort_by(|a, b| cmp(angle(a, cx, cy), angle(b, cx, cy)));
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

/// Position across the room, from the placement if there is one, else from the
/// canvas region.
fn across(e: &Element) -> f64 {
    match e.room_center() {
        Some(p) => p.x,
        None => e.bounds.center().x,
    }
}

/// Sort key for "top first": descending height in the room, or the canvas y,
/// which already grows downwards.
fn height_desc(e: &Element) -> f64 {
    match e.room_center() {
        Some(p) => -p.z,
        None => e.bounds.center().y,
    }
}

/// Depth into the room. Unplaced elements sort first, they have no depth.
fn depth(e: &Element) -> f64 {
    e.room_center().map(|p| p.y).unwrap_or(f64::MIN)
}

fn centroid(m: &[&Element]) -> (f64, f64) {
    let placed: Vec<Vec3> = m.iter().filter_map(|e| e.room_center()).collect();
    if placed.is_empty() {
        let n = m.len().max(1) as f64;
        let x = m.iter().map(|e| e.bounds.center().x).sum::<f64>() / n;
        let y = m.iter().map(|e| e.bounds.center().y).sum::<f64>() / n;
        return (x, y);
    }
    let n = placed.len() as f64;
    (
        placed.iter().map(|p| p.x).sum::<f64>() / n,
        placed.iter().map(|p| p.y).sum::<f64>() / n,
    )
}

/// Angle around the group's centre, 0 towards the stage, growing clockwise as
/// seen from above, so a ring is walked in one consistent direction.
fn angle(e: &Element, cx: f64, cy: f64) -> f64 {
    let (x, y) = match e.room_center() {
        Some(p) => (p.x, p.y),
        None => {
            let c = e.bounds.center();
            (c.x, c.y)
        }
    };
    let a = (x - cx).atan2(-(y - cy));
    if a < 0.0 {
        a + std::f64::consts::TAU
    } else {
        a
    }
}
