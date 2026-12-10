//! The room: where things actually hang.
//!
//! A slice's canvas region says which pixels it shows, not where it is in the
//! venue. Lamps have no canvas at all. So every element can also carry a
//! [`Placement`] in room coordinates, and patterns can then sweep the room
//! rather than the canvas: left to right, front to back, or up a wall.
//!
//! Coordinates are **metres**, right-handed, `z` upwards from the floor:
//!
//! * `x` across the room, 0 at the left wall seen from the audience
//! * `y` into the depth, 0 at the stage end
//! * `z` height above the floor
//!
//! Only the room box has to be measured once; everything else is placed inside
//! it. Exchange formats for lighting rigs (GDTF/MVR, which MagicQ and other
//! visualisers import) use their own unit and axis convention, so a future
//! importer converts at its edge rather than bending these coordinates.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }
    pub fn lerp(self, other: Vec3, t: f64) -> Vec3 {
        Vec3 {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            z: self.z + (other.z - self.z) * t,
        }
    }
    pub fn distance(self, other: Vec3) -> f64 {
        let (dx, dy, dz) = (other.x - self.x, other.y - self.y, other.z - self.z);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// A point on the floor plan.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}

impl Point2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Point2 { x, y }
    }
}

/// The room box, in metres. Measure it once and everything else is placed
/// inside it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Room {
    /// Across the room.
    pub width: f64,
    /// Stage end to back wall.
    pub depth: f64,
    /// Floor to ceiling.
    pub height: f64,
}

/// Which wall of the room, named from the audience's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wall {
    /// `y = 0`, the stage end.
    Stage,
    /// `y = depth`.
    Back,
    /// `x = 0`.
    Left,
    /// `x = width`.
    Right,
}

impl Room {
    pub const fn new(width: f64, depth: f64, height: f64) -> Self {
        Room {
            width,
            depth,
            height,
        }
    }

    /// Centre of the floor area, at floor level.
    pub fn center(&self) -> Vec3 {
        Vec3::new(self.width / 2.0, self.depth / 2.0, 0.0)
    }

    pub fn contains(&self, p: Vec3) -> bool {
        p.x >= 0.0
            && p.x <= self.width
            && p.y >= 0.0
            && p.y <= self.depth
            && p.z >= 0.0
            && p.z <= self.height
    }

    /// Footprint line of a wall, left to right as the audience sees it, so a
    /// surface snapped to it comes out the right way round.
    pub fn wall(&self, wall: Wall) -> (Point2, Point2) {
        match wall {
            Wall::Stage => (Point2::new(0.0, 0.0), Point2::new(self.width, 0.0)),
            Wall::Back => (
                Point2::new(0.0, self.depth),
                Point2::new(self.width, self.depth),
            ),
            Wall::Left => (Point2::new(0.0, self.depth), Point2::new(0.0, 0.0)),
            Wall::Right => (
                Point2::new(self.width, 0.0),
                Point2::new(self.width, self.depth),
            ),
        }
    }

    /// Place a surface flat against a wall, over the full wall and between two
    /// heights: the quickest way to get a projection surface into the room.
    pub fn surface_on(&self, wall: Wall, z_bottom: f64, z_top: f64) -> Placement {
        let (from, to) = self.wall(wall);
        Placement::Surface {
            from,
            to,
            z_bottom,
            z_top,
        }
    }
}

/// Where an element sits in the room.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "placement", rename_all = "snake_case")]
pub enum Placement {
    /// Not positioned yet. Patterns fall back to canvas coordinates.
    #[default]
    Unplaced,
    /// A lamp: one point in the room.
    Point { at: Vec3 },
    /// A projection or LED surface: its footprint line on the floor plan, plus
    /// the height of its lower and upper edge. A wall at an angle is covered
    /// by giving `from` and `to` different x and y.
    Surface {
        from: Point2,
        to: Point2,
        z_bottom: f64,
        z_top: f64,
    },
}

impl Placement {
    pub fn is_placed(&self) -> bool {
        !matches!(self, Placement::Unplaced)
    }

    /// Mid-point, which is what orderings and distances use.
    pub fn center(&self) -> Option<Vec3> {
        match *self {
            Placement::Unplaced => None,
            Placement::Point { at } => Some(at),
            Placement::Surface {
                from,
                to,
                z_bottom,
                z_top,
            } => Some(Vec3::new(
                (from.x + to.x) / 2.0,
                (from.y + to.y) / 2.0,
                (z_bottom + z_top) / 2.0,
            )),
        }
    }

    /// Height of a surface in metres; `None` for a lamp.
    pub fn surface_height(&self) -> Option<f64> {
        match *self {
            Placement::Surface {
                z_bottom, z_top, ..
            } => Some(z_top - z_bottom),
            _ => None,
        }
    }

    pub fn point(x: f64, y: f64, z: f64) -> Self {
        Placement::Point {
            at: Vec3::new(x, y, z),
        }
    }
}

/// A row of lamps on one truss or one bar: the usual way a club rig is built,
/// and the quickest way to get dozens of fixtures placed without typing each
/// one.
///
/// Fixtures are spaced evenly from `from` to `to`, both ends included, and get
/// consecutive DMX addresses. A fixture that would not fit in the universe
/// starts at address 1 of the next one, because a fixture split across two
/// universes is not something a console will patch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixtureLine {
    /// Used as the label prefix, e.g. `Wash Reihe 1`.
    pub name: String,
    pub from: Vec3,
    pub to: Vec3,
    pub count: usize,
    pub universe: u16,
    /// 1-based address of the first fixture.
    pub start_address: u16,
    /// Channels each fixture occupies.
    pub channels: u16,
}

impl FixtureLine {
    pub fn new(
        name: impl Into<String>,
        from: Vec3,
        to: Vec3,
        count: usize,
        universe: u16,
        start_address: u16,
        channels: u16,
    ) -> Self {
        FixtureLine {
            name: name.into(),
            from,
            to,
            count,
            universe,
            start_address,
            channels,
        }
    }

    /// Position and DMX address of each fixture in the line.
    pub fn positions(&self) -> Vec<(Vec3, u16, u16)> {
        let mut out = Vec::with_capacity(self.count);
        let mut universe = self.universe;
        let mut address = self.start_address.max(1);
        for i in 0..self.count {
            let t = if self.count <= 1 {
                0.0
            } else {
                i as f64 / (self.count - 1) as f64
            };
            if self.channels > 0 && address as u32 + self.channels as u32 - 1 > 512 {
                universe += 1;
                address = 1;
            }
            out.push((self.from.lerp(self.to, t), universe, address));
            address += self.channels.max(1);
        }
        out
    }
}
