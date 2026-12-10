//! Geometry and the objects an Advanced Output file describes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// An axis-aligned box, derived from a quad.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn center(&self) -> Point {
        Point {
            x: self.x + self.w / 2.0,
            y: self.y + self.h / 2.0,
        }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    /// Is this point inside the box? The left and top edges count as inside,
    /// so neighbouring thirds of a canvas never claim the same centre twice.
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    /// Do the two boxes share any area? Touching edges do not count.
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// Four corners as Resolume writes them (top-left, top-right, bottom-right,
/// bottom-left for an unrotated rect). Kept as a list because the file may
/// carry a different count for poly slices.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Quad {
    pub points: Vec<Point>,
}

impl Quad {
    pub fn bounds(&self) -> Rect {
        if self.points.is_empty() {
            return Rect::default();
        }
        let (mut x0, mut y0) = (f64::MAX, f64::MAX);
        let (mut x1, mut y1) = (f64::MIN, f64::MIN);
        for p in &self.points {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }
}

/// Bezier control grid and homography of a slice's warp.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Warp {
    pub control_width: u32,
    pub control_height: u32,
    pub bezier: Vec<Point>,
    pub homography_src: Vec<Point>,
    pub homography_dst: Vec<Point>,
}

impl Warp {
    /// True when the slice is actually warped, i.e. the homography moves its
    /// corners. A freshly created slice writes src == dst.
    pub fn is_warped(&self) -> bool {
        if self.homography_src.len() != self.homography_dst.len() {
            return true;
        }
        self.homography_src
            .iter()
            .zip(&self.homography_dst)
            .any(|(a, b)| (a.x - b.x).abs() > 0.5 || (a.y - b.y).abs() > 0.5)
    }
}

/// Which kind of output a screen drives.
///
/// Only the four variants below have been observed in real files
/// (`OutputDeviceDisplay`, `OutputDeviceVirtual`, `OutputDeviceSyphon`,
/// `OutputDeviceNDI`). Arena also offers Spout, Blackmagic and DMX outputs;
/// their element names are not known here, so they land in [`Self::Other`]
/// with the element name kept verbatim rather than being guessed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputDeviceKind {
    /// A physical monitor or projector output.
    Display,
    /// Arena's internal virtual output, usable as the input of another screen.
    Virtual,
    Syphon,
    Ndi,
    Other(String),
}

impl OutputDeviceKind {
    pub fn from_element(element: &str) -> Self {
        match element {
            "OutputDeviceDisplay" => Self::Display,
            "OutputDeviceVirtual" => Self::Virtual,
            "OutputDeviceSyphon" => Self::Syphon,
            "OutputDeviceNDI" => Self::Ndi,
            other => Self::Other(other.to_string()),
        }
    }

    /// Does this output end up in the room, i.e. is it something the audience
    /// can see? Virtual, Syphon and NDI feed other software (stream, capture,
    /// another screen), so a stage map hides them by default.
    pub fn is_physical(&self) -> bool {
        matches!(self, Self::Display)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputDevice {
    pub kind: OutputDeviceKind,
    pub name: String,
    pub device_id: String,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub fullscreen: Option<bool>,
}

/// A pixel block of a DMX fixture: how many pixels it has and in which
/// colour format, as the Fixture Editor defines it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PixelBlock {
    pub width: u32,
    pub height: u32,
    /// `rgb`, `rgbw`, `w` and so on, verbatim from the file.
    pub color_format: String,
    /// Pixel order inside the block, as Resolume stores it.
    pub distribution: i32,
    pub gamma: f64,
}

impl PixelBlock {
    /// Channels per pixel, derived from the colour format. Unknown formats
    /// count their letters, which is right for the usual rgb/rgbw/rgbaw.
    pub fn channels_per_pixel(&self) -> u16 {
        match self.color_format.to_lowercase().as_str() {
            "" => 1,
            other => other.chars().count() as u16,
        }
    }
    pub fn pixels(&self) -> u32 {
        self.width.max(1) * self.height.max(1)
    }
    pub fn channels(&self) -> u32 {
        self.pixels() * self.channels_per_pixel() as u32
    }
}

/// One fixture placed in a Lumiverse: it samples a region of the composition
/// canvas and sends those pixels out as DMX.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DmxSlice {
    pub unique_id: String,
    pub name: String,
    pub enabled: bool,
    /// UUID of the fixture *definition* in Resolume's Fixture Editor library.
    /// The definition itself is not in this file.
    pub fixture_uuid: Option<String>,
    /// UUID of this instance.
    pub instance_uuid: Option<String>,
    /// 1-based channel of the first pixel, counted across the Lumiverse.
    pub start_channel: u32,
    /// Region of the composition canvas this fixture takes its colours from.
    pub input_rect: Quad,
    pub pixels: Option<PixelBlock>,
}

impl DmxSlice {
    pub fn canvas_bounds(&self) -> Rect {
        self.input_rect.bounds()
    }
    /// Universe offset and 1-based address inside it, following Resolume's
    /// rule that a fixture crossing the 512-channel boundary starts in the
    /// next universe.
    pub fn universe_offset_and_address(&self) -> (u16, u16) {
        let zero = self.start_channel.saturating_sub(1);
        ((zero / 512) as u16, ((zero % 512) + 1) as u16)
    }
    pub fn channels(&self) -> u32 {
        self.pixels.as_ref().map(PixelBlock::channels).unwrap_or(0)
    }
}

/// Where a Lumiverse sends its DMX.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DmxOutput {
    pub name: String,
    pub device_id: String,
    pub framerate: Option<f64>,
    /// Output delay in ms, as Resolume labels it.
    pub delay: Option<f64>,
    /// `TT_DISABLED` when no target is set yet.
    pub target_ip: Option<String>,
    pub subnet: Option<u16>,
    pub universe: Option<u16>,
}

/// A DMX Lumiverse: Resolume's virtual set of universes, holding the fixtures
/// that are driven by pixels of the composition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DmxScreen {
    pub unique_id: String,
    pub name: String,
    pub lumiverse_id: Option<i32>,
    pub enabled: bool,
    pub hidden: bool,
    pub auto_span: bool,
    pub align_output: bool,
    pub slices: Vec<DmxSlice>,
    pub output: Option<DmxOutput>,
}

/// One screen of the Advanced Output: one output device, one or more slices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Arena's `uniqueId`, kept as a string: it is a millisecond timestamp and
    /// exceeds what a 32-bit id would hold.
    pub unique_id: String,
    pub name: String,
    pub enabled: bool,
    pub hidden: bool,
    pub slices: Vec<Slice>,
    pub output: Option<OutputDevice>,
}

/// One slice: a region of the composition canvas, placed on a screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    pub unique_id: String,
    pub name: String,
    pub enabled: bool,
    /// Name of the screen this slice belongs to, copied in while parsing so a
    /// flat slice list stays meaningful.
    pub screen_name: String,
    /// Raw `Input Source` value (e.g. `0:1`). Encoding undocumented; see the
    /// module docs of [`crate::advanced_output`].
    pub input_source: Option<String>,
    /// Region of the composition canvas this slice takes its pixels from.
    pub input_rect: Quad,
    /// Where that lands on the screen's own raster.
    pub output_rect: Quad,
    pub warp: Option<Warp>,
}

impl Slice {
    /// The canvas region as a box. This is the slice's place in the stage map:
    /// patterns and groups address slices by it.
    pub fn canvas_bounds(&self) -> Rect {
        self.input_rect.bounds()
    }
    pub fn is_warped(&self) -> bool {
        self.warp.as_ref().is_some_and(Warp::is_warped)
    }
}
