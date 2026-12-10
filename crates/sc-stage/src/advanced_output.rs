//! Reading Resolume Arena's Advanced Output layout from the file Arena itself writes.
//!
//! ## Why a file and not an API
//!
//! Arena's OSC and REST interfaces expose the composition (layers, clips,
//! columns) but **not** the Advanced Output: there is no documented request
//! that returns screens or slices, and Resolume's own forum carries this as an
//! open feature request. The layout is, however, written to disk as XML:
//!
//! | File | Root element | Written by Arena |
//! |---|---|---|
//! | `<documents>/Resolume Arena/Preferences/AdvancedOutput.xml` | `ScreenSetup` | read at launch, **overwritten on quit** |
//! | `<documents>/Resolume Arena/Presets/Advanced Output/<name>.xml` | `XmlState` wrapping `ScreenSetup` | on *Presets → Save As* |
//!
//! Both roots are accepted here. Reading the preset form is the safer one: the
//! live file is rewritten when Arena quits, so a layout read from it is only
//! valid for the session it was read in.
//!
//! ## Verification state
//!
//! Element and attribute names were read off **real preset files written by
//! Resolume Arena 7.21.0 (rev 37521)** (see `tests/fixtures`), not from
//! documentation: Resolume publishes no schema for this file. Everything the
//! tests assert is therefore *verified against real files of that version*;
//! anything a future version renames will surface as a missing field rather
//! than a wrong number, because unknown elements are skipped and missing
//! values stay `None`.
//!
//! ## What the file does and does not tell us
//!
//! It gives the **geometry**: which region of the composition canvas
//! (`InputRect`) each slice takes, where that lands on its screen
//! (`OutputRect`), the warp, and which physical output the screen drives. It
//! does **not** say what content is visible in a slice: a slice whose
//! `Input Source` is the composition shows whatever the layer stack composites
//! into that canvas region. The `input_source` string is kept raw for that
//! reason; its encoding is not documented (observed values: `0:1` for the
//! composition, other indices for a single layer or an unassigned input).

use crate::model::{
    DmxOutput, DmxScreen, DmxSlice, OutputDeviceKind, PixelBlock, Point, Quad, Screen, Slice, Warp,
};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// Everything one Advanced Output file describes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdvancedOutput {
    /// Preset name (`XmlState name="…"`); `None` for the live `ScreenSetup` file.
    pub preset_name: Option<String>,
    /// Arena version that wrote the file, if the file carries `versionInfo`.
    pub version: Option<Version>,
    /// `CurrentCompositionTextureSize`: the full canvas all `InputRect`s index into.
    pub canvas: Option<(f64, f64)>,
    pub screens: Vec<Screen>,
    /// DMX Lumiverses: fixtures driven by pixels of the composition.
    #[serde(default)]
    pub dmx_screens: Vec<DmxScreen>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Version {
    pub name: String,
    pub major: u32,
    pub minor: u32,
    pub micro: u32,
    pub revision: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("not a Resolume Advanced Output file: no ScreenSetup element found")]
    NotAScreenSetup,
}

impl AdvancedOutput {
    /// Parse either file form (preset `XmlState` or live `ScreenSetup`).
    pub fn parse(xml: &str) -> Result<Self, ParseError> {
        let mut rd = Reader::from_str(xml);
        rd.config_mut().trim_text(true);

        let mut out = AdvancedOutput {
            preset_name: None,
            version: None,
            canvas: None,
            screens: Vec::new(),
            dmx_screens: Vec::new(),
        };
        let mut saw_screen_setup = false;

        // Where we are. Resolume repeats `Params`/`Param` blocks at every level,
        // so a flat walk needs to know which object the current block belongs to.
        let mut in_guides = false;
        let mut in_output_device = false;
        let mut params_group: Vec<String> = Vec::new();
        let mut screen: Option<Screen> = None;
        let mut slice: Option<Slice> = None;
        let mut dmx_screen: Option<DmxScreen> = None;
        let mut dmx_slice: Option<DmxSlice> = None;
        let mut pixels: Option<PixelBlock> = None;
        let mut warp: Option<Warp> = None;
        // Where the next `<v x= y=>` belongs.
        let mut sink = VecSink::None;

        loop {
            let ev = rd.read_event()?;
            match ev {
                Event::Eof => break,
                Event::Start(ref e) | Event::Empty(ref e) => {
                    let empty = matches!(ev, Event::Empty(_));
                    let tag = local_name(e);
                    match tag.as_str() {
                        "XmlState" => out.preset_name = attr(e, "name"),
                        "ScreenSetup" => saw_screen_setup = true,
                        "versionInfo" => {
                            out.version = Some(Version {
                                name: attr(e, "name").unwrap_or_default(),
                                major: num(e, "majorVersion").unwrap_or(0.0) as u32,
                                minor: num(e, "minorVersion").unwrap_or(0.0) as u32,
                                micro: num(e, "microVersion").unwrap_or(0.0) as u32,
                                revision: num(e, "revision").unwrap_or(0.0) as u32,
                            });
                        }
                        "CurrentCompositionTextureSize" => {
                            out.canvas = match (num(e, "width"), num(e, "height")) {
                                (Some(w), Some(h)) => Some((w, h)),
                                _ => None,
                            };
                        }
                        "DmxScreen" => {
                            dmx_screen = Some(DmxScreen {
                                unique_id: attr(e, "uniqueId").unwrap_or_default(),
                                name: attr(e, "name").unwrap_or_default(),
                                lumiverse_id: num(e, "LumiverseId").map(|v| v as i32),
                                enabled: true,
                                hidden: false,
                                auto_span: true,
                                align_output: true,
                                slices: Vec::new(),
                                output: None,
                            });
                        }
                        "DmxSlice" => {
                            dmx_slice = Some(DmxSlice {
                                unique_id: attr(e, "uniqueId").unwrap_or_default(),
                                name: String::new(),
                                enabled: true,
                                fixture_uuid: None,
                                instance_uuid: None,
                                start_channel: 1,
                                input_rect: Quad::default(),
                                pixels: None,
                            });
                        }
                        "ParamFixturePixels" => {
                            if !empty {
                                pixels = Some(PixelBlock {
                                    width: 1,
                                    height: 1,
                                    color_format: String::new(),
                                    distribution: 0,
                                    gamma: 1.0,
                                });
                            }
                        }
                        // The fixture instance inside a DmxSlice; the definition
                        // it points at lives in Resolume's own library.
                        "Fixture" => {
                            if let Some(ds) = dmx_slice.as_mut() {
                                ds.instance_uuid = attr(e, "uuid");
                            }
                        }
                        "Screen" => {
                            screen = Some(Screen {
                                unique_id: attr(e, "uniqueId").unwrap_or_default(),
                                name: attr(e, "name").unwrap_or_default(),
                                enabled: true,
                                hidden: false,
                                slices: Vec::new(),
                                output: None,
                            });
                        }
                        // Guides carry their own Params/Param blocks; skip their values.
                        "guides" => in_guides = !empty,
                        "Slice" => {
                            slice = Some(Slice {
                                unique_id: attr(e, "uniqueId").unwrap_or_default(),
                                name: attr(e, "name").unwrap_or_default(),
                                enabled: true,
                                screen_name: screen
                                    .as_ref()
                                    .map(|s| s.name.clone())
                                    .unwrap_or_default(),
                                input_source: None,
                                input_rect: Quad::default(),
                                output_rect: Quad::default(),
                                warp: None,
                            });
                        }
                        "Params" => {
                            if !empty {
                                params_group.push(attr(e, "name").unwrap_or_default());
                            }
                        }
                        "Param" | "ParamChoice" | "ParamRange" => {
                            if in_guides {
                                continue;
                            }
                            let pname = attr(e, "name").unwrap_or_default();
                            let value = attr(e, "value");
                            let group = params_group.last().map(String::as_str).unwrap_or("");
                            // Pixel block of a DMX fixture.
                            if let Some(px) = pixels.as_mut() {
                                match pname.as_str() {
                                    "Width" => {
                                        px.width = value.and_then(|v| v.parse().ok()).unwrap_or(1)
                                    }
                                    "Height" => {
                                        px.height = value.and_then(|v| v.parse().ok()).unwrap_or(1)
                                    }
                                    "Color Format" => px.color_format = value.unwrap_or_default(),
                                    "Distribution" => {
                                        px.distribution =
                                            value.and_then(|v| v.parse().ok()).unwrap_or(0)
                                    }
                                    "Gamma" => {
                                        px.gamma = value.and_then(|v| v.parse().ok()).unwrap_or(1.0)
                                    }
                                    _ => {}
                                }
                                continue;
                            }
                            // Output parameters of a Lumiverse.
                            if in_output_device && dmx_screen.is_some() {
                                if let Some(out) =
                                    dmx_screen.as_mut().and_then(|d| d.output.as_mut())
                                {
                                    match pname.as_str() {
                                        "Framerate" => {
                                            out.framerate = value.and_then(|v| v.parse().ok())
                                        }
                                        "Delay" => out.delay = value.and_then(|v| v.parse().ok()),
                                        "TargetIP" => out.target_ip = value,
                                        "Subnet" => {
                                            out.subnet = value
                                                .and_then(|v| v.parse::<f64>().ok())
                                                .map(|v| v as u16)
                                        }
                                        "Universe" => {
                                            out.universe = value
                                                .and_then(|v| v.parse::<f64>().ok())
                                                .map(|v| v as u16)
                                        }
                                        _ => {}
                                    }
                                }
                                continue;
                            }
                            if let Some(ds) = dmx_slice.as_mut() {
                                match (group, pname.as_str()) {
                                    ("Common", "Name") => {
                                        if let Some(v) = value {
                                            ds.name = v;
                                        }
                                    }
                                    ("Common", "Enabled") => {
                                        ds.enabled = value.as_deref() != Some("0")
                                    }
                                    ("Input", "Fixture") => ds.fixture_uuid = value,
                                    ("Input", "Start Channel") => {
                                        ds.start_channel = value
                                            .and_then(|v| v.parse::<f64>().ok())
                                            .map(|v| v as u32)
                                            .unwrap_or(1)
                                    }
                                    _ => {}
                                }
                                continue;
                            }
                            if let Some(d) = dmx_screen.as_mut() {
                                if group == "Params" {
                                    match pname.as_str() {
                                        "Name" => {
                                            if let Some(v) = value {
                                                d.name = v;
                                            }
                                        }
                                        "Enabled" => d.enabled = value.as_deref() != Some("0"),
                                        "Hidden" => d.hidden = value.as_deref() == Some("1"),
                                        "Auto Span" => d.auto_span = value.as_deref() != Some("0"),
                                        "Align Output" => {
                                            d.align_output = value.as_deref() != Some("0")
                                        }
                                        _ => {}
                                    }
                                }
                                continue;
                            }
                            if let Some(sl) = slice.as_mut() {
                                match (group, pname.as_str()) {
                                    ("Common", "Name") => {
                                        if let Some(v) = value {
                                            sl.name = v;
                                        }
                                    }
                                    ("Common", "Enabled") => {
                                        sl.enabled = value.as_deref() != Some("0");
                                    }
                                    ("Input", "Input Source") => sl.input_source = value,
                                    _ => {}
                                }
                            } else if let Some(sc) = screen.as_mut() {
                                // Screen's own identity block is `Params name="Params"`.
                                if group == "Params" {
                                    match pname.as_str() {
                                        "Name" => {
                                            if let Some(v) = value {
                                                sc.name = v;
                                            }
                                        }
                                        "Enabled" => sc.enabled = value.as_deref() != Some("0"),
                                        "Hidden" => sc.hidden = value.as_deref() == Some("1"),
                                        _ => {}
                                    }
                                }
                            }
                        }
                        "InputRect" => sink = VecSink::InputRect,
                        "OutputRect" => sink = VecSink::OutputRect,
                        "Warper" => warp = Some(Warp::default()),
                        "BezierWarper" => {
                            if let Some(w) = warp.as_mut() {
                                w.control_width = num(e, "controlWidth").unwrap_or(0.0) as u32;
                                w.control_height = num(e, "controlHeight").unwrap_or(0.0) as u32;
                            }
                        }
                        "vertices" => sink = VecSink::Bezier,
                        "src" => sink = VecSink::HomographySrc,
                        "dst" => sink = VecSink::HomographyDst,
                        "OutputDevice" => in_output_device = !empty,
                        "v" => {
                            let p = Point {
                                x: num(e, "x").unwrap_or(0.0),
                                y: num(e, "y").unwrap_or(0.0),
                            };
                            if let (VecSink::InputRect, Some(ds)) = (&sink, dmx_slice.as_mut()) {
                                ds.input_rect.points.push(p);
                                continue;
                            }
                            match (&sink, slice.as_mut(), warp.as_mut()) {
                                (VecSink::InputRect, Some(sl), _) => sl.input_rect.points.push(p),
                                (VecSink::OutputRect, Some(sl), _) => sl.output_rect.points.push(p),
                                (VecSink::Bezier, _, Some(w)) => w.bezier.push(p),
                                (VecSink::HomographySrc, _, Some(w)) => w.homography_src.push(p),
                                (VecSink::HomographyDst, _, Some(w)) => w.homography_dst.push(p),
                                _ => {}
                            }
                        }
                        "OutputDeviceDmx" if in_output_device => {
                            if let Some(d) = dmx_screen.as_mut() {
                                d.output = Some(DmxOutput {
                                    name: attr(e, "name").unwrap_or_default(),
                                    device_id: attr(e, "deviceId").unwrap_or_default(),
                                    framerate: None,
                                    delay: None,
                                    target_ip: None,
                                    subnet: None,
                                    universe: None,
                                });
                            }
                        }
                        other if in_output_device && other.starts_with("OutputDevice") => {
                            if let Some(sc) = screen.as_mut() {
                                sc.output = Some(crate::model::OutputDevice {
                                    kind: OutputDeviceKind::from_element(other),
                                    name: attr(e, "name").unwrap_or_default(),
                                    device_id: attr(e, "deviceId").unwrap_or_default(),
                                    width: num(e, "width"),
                                    height: num(e, "height"),
                                    fullscreen: attr(e, "fullscreen").map(|v| v == "1"),
                                });
                            }
                        }
                        _ => {}
                    }
                }
                Event::End(ref e) => match e.local_name().as_ref() {
                    "guides" => in_guides = false,
                    "OutputDevice" => in_output_device = false,
                    "Params" => {
                        params_group.pop();
                    }
                    "InputRect" | "OutputRect" | "vertices" | "src" | "dst" => sink = VecSink::None,
                    "Warper" => {
                        if let (Some(sl), Some(w)) = (slice.as_mut(), warp.take()) {
                            sl.warp = Some(w);
                        }
                    }
                    "ParamFixturePixels" => {
                        if let (Some(ds), Some(px)) = (dmx_slice.as_mut(), pixels.take()) {
                            ds.pixels = Some(px);
                        }
                    }
                    "DmxSlice" => {
                        if let (Some(d), Some(ds)) = (dmx_screen.as_mut(), dmx_slice.take()) {
                            d.slices.push(ds);
                        }
                    }
                    "DmxScreen" => {
                        if let Some(d) = dmx_screen.take() {
                            out.dmx_screens.push(d);
                        }
                    }
                    "Slice" => {
                        if let (Some(sc), Some(sl)) = (screen.as_mut(), slice.take()) {
                            sc.slices.push(sl);
                        }
                    }
                    "Screen" => {
                        if let Some(sc) = screen.take() {
                            out.screens.push(sc);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        if !saw_screen_setup {
            return Err(ParseError::NotAScreenSetup);
        }
        Ok(out)
    }

    /// Every slice of every screen, in file order, screen name carried along.
    pub fn slices(&self) -> impl Iterator<Item = &Slice> {
        self.screens.iter().flat_map(|s| s.slices.iter())
    }
}

enum VecSink {
    None,
    InputRect,
    OutputRect,
    Bezier,
    HomographySrc,
    HomographyDst,
}

fn local_name(e: &BytesStart<'_>) -> String {
    e.local_name().as_ref().to_owned()
}

fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find_map(|a| (a.key.local_name().as_ref() == name).then(|| a.value.clone().into_owned()))
}

fn num(e: &BytesStart<'_>, name: &str) -> Option<f64> {
    attr(e, name)?.parse().ok()
}
