//! Writing a DMX Lumiverse into a Resolume Advanced Output preset.
//!
//! With a Lumiverse, Arena drives real lamps from pixels of the composition.
//! That makes a light chase the same thing as a video chase: a region of the
//! canvas that changes in time. SYNC CORE can therefore lay the lamps out and
//! let Resolume run the show on its own, with no console and nothing of ours
//! in the signal path.
//!
//! ## How this writes
//!
//! It does **not** rebuild the preset. The generated `DmxScreen` block is
//! inserted into the file the user exported, directly before `</screens>`, and
//! every other byte stays as Arena wrote it. A Lumiverse is additive: the video
//! screens keep their slices, their warps and their outputs, so the video
//! output cannot change by adding one.
//!
//! ## What it cannot do
//!
//! The fixture *definition* (how many pixels, which colour format) lives in
//! Resolume's own Fixture Editor library; the preset only references it by
//! UUID. So a plan must carry the UUID of a definition that already exists on
//! that machine. Copy it out of an export, as [`crate::AdvancedOutput`] reads
//! it.
//!
//! ## Verification state
//!
//! The element and attribute shape is copied from a real preset written by
//! Arena 7.29.0 (rev 33052) with a Lumiverse added by hand, which ships as a
//! test fixture. Generated files are parsed back by this crate's own reader in
//! the tests, but **no generated file has been loaded into Arena yet**: before
//! a show, import one once and check the fixtures light up on the expected
//! addresses.

use crate::model::{PixelBlock, Rect};
use crate::stage::{Element, ElementKind};

/// One fixture to place in the Lumiverse.
#[derive(Debug, Clone, PartialEq)]
pub struct LumiverseFixture {
    pub name: String,
    /// Arena's `uniqueId` for this slice. Generated from the plan's base when
    /// left empty; set it to reproduce an existing file exactly.
    pub unique_id: Option<u64>,
    /// UUID of the fixture *instance*, as opposed to the definition.
    pub instance_uuid: Option<String>,
    /// UUID of the fixture definition in Resolume's library.
    pub fixture_uuid: String,
    /// 1-based first channel, counted across the Lumiverse.
    pub start_channel: u32,
    /// Region of the composition canvas this fixture samples.
    pub rect: Rect,
    pub pixels: PixelBlock,
}

/// A Lumiverse to write into a preset.
#[derive(Debug, Clone, PartialEq)]
pub struct LumiversePlan {
    pub name: String,
    pub lumiverse_id: i32,
    pub subnet: u16,
    pub universe: u16,
    pub framerate: f64,
    /// Output delay in ms, as Arena labels it.
    pub delay: f64,
    /// `TT_DISABLED` until an Art-Net target is set in Arena.
    pub target_ip: String,
    pub fixtures: Vec<LumiverseFixture>,
    /// Base for the `uniqueId`s, which Arena writes as millisecond timestamps.
    /// Fixed here so a generated file is reproducible.
    pub base_id: u64,
    /// Appended to the DMX output device's name when the preset already has a
    /// device called `Lumiverse`. Set by [`Self::inject`].
    pub device_suffix: Option<String>,
    /// `uniqueId` of the screen itself; derived from `base_id` when empty.
    pub unique_id: Option<u64>,
    /// `idHash` of the DMX output device. Arena writes a runtime value here
    /// (consecutive for displays, timestamp-like for virtual outputs), so it
    /// is not derivable from the name; left empty, one is derived from
    /// `base_id`.
    pub id_hash: Option<u64>,
}

impl Default for LumiversePlan {
    fn default() -> Self {
        LumiversePlan {
            name: "SYNC CORE".into(),
            lumiverse_id: 0,
            subnet: 0,
            universe: 0,
            framerate: 30.0,
            delay: 40.0,
            target_ip: "TT_DISABLED".into(),
            fixtures: Vec::new(),
            base_id: 1_800_000_000_000,
            device_suffix: None,
            unique_id: None,
            id_hash: None,
        }
    }
}

/// How a row of fixtures is laid out on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripLayout {
    /// Top-left corner of the first fixture.
    pub origin_x: f64,
    pub origin_y: f64,
    /// Edge length of one pixel cell, in canvas pixels.
    pub cell: f64,
    /// Gap between two fixtures, in canvas pixels.
    pub gap: f64,
}

impl Default for StripLayout {
    fn default() -> Self {
        // 32 px per pixel matches what Arena writes for a hand-placed 16-pixel
        // fixture (a 512x32 strip), so a generated layout looks like a
        // hand-made one in the Advanced Output window.
        StripLayout {
            origin_x: 0.0,
            origin_y: 0.0,
            cell: 32.0,
            gap: 32.0,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum InjectError {
    #[error(
        "fixture {uuid} is already in this preset with a {have_w}x{have_h} {have_format} pixel \
         block, but the plan says {want_w}x{want_h} {want_format}; Arena takes the definition \
         from its own library, and a contradicting block crashes it"
    )]
    PixelBlockMismatch {
        uuid: String,
        have_w: u32,
        have_h: u32,
        have_format: String,
        want_w: u32,
        want_h: u32,
        want_format: String,
    },
    #[error("not an Advanced Output preset: no </screens> found")]
    NoScreens,
    #[error(
        "the preset has no Lumiverse named '{0}'; create it in Arena first (Output, Advanced, add DMX Lumiverse) and export again"
    )]
    NoSuchLumiverse(String),
    #[error("the preset already has a Lumiverse named '{0}'; rename the plan or remove that one")]
    Duplicate(String),
    #[error(
        "the preset has more than one Lumiverse named '{0}'; rename them in Arena so the name says which one is meant"
    )]
    AmbiguousLumiverse(String),
    #[error("slice id {0} is already in the preset; leave the id unset so a free one is taken")]
    IdTaken(u64),
}

impl LumiversePlan {
    /// Name of the DMX output device. Arena calls the first one `Lumiverse`.
    pub fn device_id(&self) -> String {
        match &self.device_suffix {
            Some(sfx) => format!("Lumiverse{sfx}"),
            None => "Lumiverse".to_string(),
        }
    }

    /// Lay fixtures out in one row, with consecutive DMX channels.
    ///
    /// Every fixture gets the same definition and pixel block; that is the
    /// usual case for a row of washes or strobes. Channels follow on from each
    /// other, which is what Arena's Auto Span expects.
    pub fn strip(
        name: impl Into<String>,
        fixture_uuid: impl Into<String>,
        pixels: PixelBlock,
        count: usize,
        layout: StripLayout,
        first_channel: u32,
    ) -> Self {
        let uuid = fixture_uuid.into();
        let w = pixels.width.max(1) as f64 * layout.cell;
        let h = pixels.height.max(1) as f64 * layout.cell;
        let step = pixels.channels();
        let fixtures = (0..count)
            .map(|i| LumiverseFixture {
                name: format!(
                    "{} - {}",
                    first_channel + i as u32 * step,
                    first_channel + (i as u32 + 1) * step - 1
                ),
                unique_id: None,
                instance_uuid: None,
                fixture_uuid: uuid.clone(),
                start_channel: first_channel + i as u32 * step,
                rect: Rect {
                    x: layout.origin_x + i as f64 * (w + layout.gap),
                    y: layout.origin_y,
                    w,
                    h,
                },
                pixels: pixels.clone(),
            })
            .collect();
        LumiversePlan {
            name: name.into(),
            fixtures,
            ..Default::default()
        }
    }

    /// Lay out the fixtures of a stage map, keeping the DMX addresses they
    /// already have. Use this when the patch is fixed and Resolume has to fit
    /// around it.
    pub fn from_elements(
        name: impl Into<String>,
        fixture_uuid: impl Into<String>,
        pixels: PixelBlock,
        elements: &[&Element],
        layout: StripLayout,
    ) -> Self {
        let uuid = fixture_uuid.into();
        let w = pixels.width.max(1) as f64 * layout.cell;
        let h = pixels.height.max(1) as f64 * layout.cell;
        let fixtures = elements
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let ElementKind::Fixture {
                    universe, address, ..
                } = &e.kind
                else {
                    return None;
                };
                Some(LumiverseFixture {
                    name: e.label.clone(),
                    unique_id: None,
                    instance_uuid: None,
                    fixture_uuid: uuid.clone(),
                    // Channels are counted across the Lumiverse, so a fixture
                    // in universe n sits 512*n channels in.
                    start_channel: *universe as u32 * 512 + *address as u32,
                    rect: Rect {
                        x: layout.origin_x + i as f64 * (w + layout.gap),
                        y: layout.origin_y,
                        w,
                        h,
                    },
                    pixels: pixels.clone(),
                })
            })
            .collect();
        LumiversePlan {
            name: name.into(),
            fixtures,
            ..Default::default()
        }
    }

    /// Width and height the layout needs on the canvas.
    pub fn extent(&self) -> Rect {
        if self.fixtures.is_empty() {
            return Rect::default();
        }
        let (mut x0, mut y0) = (f64::MAX, f64::MAX);
        let (mut x1, mut y1) = (f64::MIN, f64::MIN);
        for f in &self.fixtures {
            x0 = x0.min(f.rect.x);
            y0 = y0.min(f.rect.y);
            x1 = x1.max(f.rect.right());
            y1 = y1.max(f.rect.bottom());
        }
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    /// Add this plan's fixtures to a Lumiverse that **Arena itself created**,
    /// leaving everything else in the file byte for byte.
    ///
    /// This is the safe path. Creating a Lumiverse from scratch means
    /// inventing its DMX output device's `idHash`, a runtime value of Arena's
    /// that cannot be derived from the name (displays get consecutive ones,
    /// virtual outputs timestamp-like ones). Adding slices to an existing one
    /// invents nothing but slice ids, which are checked here.
    pub fn add_to_lumiverse(
        &self,
        preset_xml: &str,
        lumiverse_name: &str,
    ) -> Result<String, InjectError> {
        self.check_pixel_blocks(preset_xml)?;

        // Find the named Lumiverse and the end of its slice list.
        let needle = format!("<DmxScreen name=\"{}\"", xml_escape(lumiverse_name));
        let screen_at = preset_xml
            .find(&needle)
            .ok_or_else(|| InjectError::NoSuchLumiverse(lumiverse_name.to_string()))?;
        if preset_xml.matches(&needle).count() > 1 {
            return Err(InjectError::AmbiguousLumiverse(lumiverse_name.to_string()));
        }
        let screen_end = preset_xml[screen_at..]
            .find("</DmxScreen>")
            .map(|i| screen_at + i)
            .ok_or_else(|| InjectError::NoSuchLumiverse(lumiverse_name.to_string()))?;
        let layers_end = preset_xml[screen_at..screen_end]
            .rfind("</layers>")
            .map(|i| screen_at + i)
            .ok_or_else(|| InjectError::NoSuchLumiverse(lumiverse_name.to_string()))?;
        let line_start = preset_xml[..layers_end]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let indent: String = preset_xml[line_start..layers_end]
            .chars()
            .take_while(|c| *c == '\t' || *c == ' ')
            .collect();

        // Ids continue after the file's own, so they stay in Arena's range and
        // cannot collide with anything already in it. An id the plan brings
        // itself is checked against the file and against the plan.
        let mut taken = unique_ids(preset_xml);
        let next_id = taken.iter().max().copied().unwrap_or(0) + 1;
        let mut body = String::new();
        for (n, f) in self.fixtures.iter().enumerate() {
            let id = f.unique_id.unwrap_or(next_id + n as u64);
            if !taken.insert(id) {
                return Err(InjectError::IdTaken(id));
            }
            body.push_str(&self.fixture_xml(&format!("{indent}\t"), id, n, f));
        }

        let mut out = String::with_capacity(preset_xml.len() + body.len());
        out.push_str(&preset_xml[..line_start]);
        out.push_str(&body);
        out.push_str(&preset_xml[line_start..]);
        Ok(out)
    }

    /// Insert a whole new Lumiverse, leaving everything else byte for byte.
    ///
    /// Prefer [`Self::add_to_lumiverse`]: this one has to invent the output
    /// device's `idHash`, which Arena assigns at runtime.
    pub fn inject(&self, preset_xml: &str) -> Result<String, InjectError> {
        if preset_xml.contains(&format!("value=\"{}\"/>", xml_escape(&self.name)))
            && preset_xml.contains("<DmxScreen")
        {
            return Err(InjectError::Duplicate(self.name.clone()));
        }
        self.check_pixel_blocks(preset_xml)?;

        // Arena identifies a Lumiverse by its LumiverseId and its DMX output
        // device by deviceId. Two screens claiming the same identity is what a
        // preset must never contain, so a plan dropped into a file that
        // already has Lumiverses takes the next free id and its own device id.
        let mut plan = self.clone();
        let existing: Vec<(i32, String)> = crate::AdvancedOutput::parse(preset_xml)
            .map(|ao| {
                ao.dmx_screens
                    .iter()
                    .map(|d| {
                        (
                            d.lumiverse_id.unwrap_or(0),
                            d.output
                                .as_ref()
                                .map(|o| o.device_id.clone())
                                .unwrap_or_default(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if existing.iter().any(|(id, _)| *id == plan.lumiverse_id) {
            plan.lumiverse_id = existing.iter().map(|(id, _)| *id).max().unwrap_or(0) + 1;
        }
        if existing.iter().any(|(_, dev)| dev == &plan.device_id()) {
            plan.device_suffix = Some(format!(" {}", plan.lumiverse_id + 1));
        }

        let at = preset_xml
            .rfind("</screens>")
            .ok_or(InjectError::NoScreens)?;
        // Cut at the start of the closing line, not at the tag: its own
        // indentation sits in front of it and must not be duplicated. The
        // block is then indented one level deeper, like a screen.
        let line_start = preset_xml[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let indent: String = preset_xml[line_start..at]
            .chars()
            .take_while(|c| *c == '\t' || *c == ' ')
            .collect();
        let mut out = String::with_capacity(preset_xml.len() + 4096);
        out.push_str(&preset_xml[..line_start]);
        out.push_str(&plan.to_xml(&format!("{indent}\t")));
        out.push_str(&preset_xml[line_start..]);
        Ok(out)
    }

    /// A fixture already in the preset tells us what its definition looks
    /// like. Writing a different pixel block for the same UUID is refused.
    fn check_pixel_blocks(&self, preset_xml: &str) -> Result<(), InjectError> {
        let Ok(existing) = crate::AdvancedOutput::parse(preset_xml) else {
            return Ok(());
        };
        for d in &existing.dmx_screens {
            for s in &d.slices {
                let (Some(uuid), Some(px)) = (s.fixture_uuid.as_deref(), s.pixels.as_ref()) else {
                    continue;
                };
                for f in &self.fixtures {
                    if f.fixture_uuid == uuid
                        && (f.pixels.width != px.width
                            || f.pixels.height != px.height
                            || f.pixels.color_format != px.color_format)
                    {
                        return Err(InjectError::PixelBlockMismatch {
                            uuid: uuid.to_string(),
                            have_w: px.width,
                            have_h: px.height,
                            have_format: px.color_format.clone(),
                            want_w: f.pixels.width,
                            want_h: f.pixels.height,
                            want_format: f.pixels.color_format.clone(),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// The `DmxScreen` block on its own, indented with `indent`.
    pub fn to_xml(&self, indent: &str) -> String {
        let i = indent;
        let mut s = String::new();
        s.push_str(&format!(
            "{i}<DmxScreen name=\"{}\" uniqueId=\"{}\" LumiverseId=\"{}\">\n",
            xml_escape(&self.name),
            self.unique_id.unwrap_or(self.base_id),
            self.lumiverse_id
        ));
        s.push_str(&format!("{i}\t<Params name=\"Params\">\n"));
        s.push_str(&format!(
            "{i}\t\t<Param name=\"Name\" T=\"STRING\" default=\"\" value=\"{}\"/>\n",
            xml_escape(&self.name)
        ));
        for (n, v) in [
            ("Enabled", 1),
            ("Hidden", 0),
            ("Auto Span", 1),
            ("Align Output", 1),
        ] {
            s.push_str(&format!(
                "{i}\t\t<Param name=\"{n}\" T=\"BOOL\" default=\"{v}\" value=\"{v}\"/>\n"
            ));
        }
        s.push_str(&format!("{i}\t</Params>\n"));
        s.push_str(&color_params(&format!("{i}\t")));
        s.push_str(&guides(&format!("{i}\t")));

        s.push_str(&format!("{i}\t<layers>\n"));
        for (n, f) in self.fixtures.iter().enumerate() {
            let id = f.unique_id.unwrap_or(self.base_id + 1 + n as u64);
            s.push_str(&self.fixture_xml(&format!("{i}\t\t"), id, n, f));
        }
        s.push_str(&format!("{i}\t</layers>\n"));

        s.push_str(&format!("{i}\t<OutputDevice>\n"));
        s.push_str(&format!(
            "{i}\t\t<OutputDeviceDmx name=\"{dev}\" deviceId=\"{dev}\" idHash=\"{}\">\n",
            self.id_hash
                .unwrap_or_else(|| self.base_id.wrapping_mul(2_654_435_761)),
            dev = xml_escape(&self.device_id())
        ));
        s.push_str(&format!("{i}\t\t\t<Params name=\"Params\">\n"));
        s.push_str(&range(
            &format!("{i}\t\t\t\t"),
            "Framerate",
            self.framerate,
            30.0,
            1.0,
            40.0,
        ));
        s.push_str(&range(
            &format!("{i}\t\t\t\t"),
            "Delay",
            self.delay,
            40.0,
            0.0,
            150.0,
        ));
        s.push_str(&format!(
            "{i}\t\t\t\t<ParamChoice name=\"Dmx Interface\" T=\"INT32\" default=\"0\" value=\"0\" storeChoices=\"0\"/>\n"
        ));
        s.push_str(&format!("{i}\t\t\t</Params>\n"));
        s.push_str(&format!("{i}\t\t\t<DmxOutputParams name=\"Params\">\n"));
        s.push_str(&format!(
            "{i}\t\t\t\t<Param name=\"TargetIP\" default=\"TT_DISABLED\" value=\"{}\"/>\n",
            xml_escape(&self.target_ip)
        ));
        s.push_str(&range(
            &format!("{i}\t\t\t\t"),
            "Subnet",
            self.subnet as f64,
            0.0,
            0.0,
            15.0,
        ));
        s.push_str(&range(
            &format!("{i}\t\t\t\t"),
            "Universe",
            self.universe as f64,
            0.0,
            0.0,
            15.0,
        ));
        s.push_str(&format!("{i}\t\t\t</DmxOutputParams>\n"));
        s.push_str(&format!("{i}\t\t</OutputDeviceDmx>\n"));
        s.push_str(&format!("{i}\t</OutputDevice>\n"));
        s.push_str(&format!("{i}</DmxScreen>\n"));
        s
    }

    fn fixture_xml(&self, i: &str, id: u64, n: usize, f: &LumiverseFixture) -> String {
        let mut s = String::new();
        s.push_str(&format!("{i}<DmxSlice uniqueId=\"{id}\">\n"));
        s.push_str(&format!("{i}\t<Params name=\"Common\">\n"));
        s.push_str(&format!(
            "{i}\t\t<Param name=\"Name\" T=\"STRING\" default=\"Layer\" value=\"{}\"/>\n",
            xml_escape(&f.name)
        ));
        s.push_str(&format!(
            "{i}\t\t<Param name=\"Enabled\" T=\"BOOL\" default=\"1\" value=\"1\"/>\n"
        ));
        s.push_str(&format!("{i}\t</Params>\n"));

        s.push_str(&format!("{i}\t<Params name=\"Input\">\n"));
        s.push_str(&format!(
            "{i}\t\t<ParamChoice name=\"Input Source\" default=\"0:1\" value=\"0:1\" storeChoices=\"0\"/>\n"
        ));
        s.push_str(&format!(
            "{i}\t\t<Param name=\"Input Opacity\" T=\"BOOL\" default=\"1\" value=\"1\"/>\n"
        ));
        s.push_str(&format!(
            "{i}\t\t<Param name=\"Input Bypass/Solo\" T=\"BOOL\" default=\"1\" value=\"1\"/>\n"
        ));
        s.push_str(&format!(
            "{i}\t\t<ParamChoice name=\"Fixture\" T=\"STRING\" default=\"\" value=\"{}\" storeChoices=\"0\"/>\n",
            xml_escape(&f.fixture_uuid)
        ));
        s.push_str(&range(
            &format!("{i}\t\t"),
            "Start Channel",
            f.start_channel as f64,
            1.0,
            1.0,
            131_072.0,
        ));
        s.push_str(&format!(
            "{i}\t\t<ParamChoice name=\"Filter Mode\" T=\"INT32\" default=\"0\" value=\"0\" storeChoices=\"0\"/>\n"
        ));
        s.push_str(&format!("{i}\t</Params>\n"));
        s.push_str(&slice_output_params(&format!("{i}\t")));

        s.push_str(&rect_xml(&format!("{i}\t"), "InputRect", f.rect));
        s.push_str(&format!("{i}\t<OutputRect orientation=\"0\">\n"));
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            s.push_str(&format!("{i}\t\t<v x=\"{x}\" y=\"{y}\"/>\n"));
        }
        s.push_str(&format!("{i}\t</OutputRect>\n"));

        s.push_str(&format!(
            "{i}\t<FixtureInstance name=\"FixtureInstance\">\n"
        ));
        s.push_str(&format!(
            "{i}\t\t<Fixture name=\"Fixture\" uuid=\"{}\" fixtureName=\"\">\n",
            f.instance_uuid
                .clone()
                .unwrap_or_else(|| instance_uuid(self.base_id, n))
        ));
        s.push_str(&format!("{i}\t\t\t<Params name=\"Params\">\n"));
        s.push_str(&format!(
            "{i}\t\t\t\t<ParamFixturePixels storage=\"0\" name=\"Pixels\">\n"
        ));
        let p = &format!("{i}\t\t\t\t\t");
        s.push_str(&range(p, "Width", f.pixels.width as f64, 1.0, 1.0, 512.0));
        s.push_str(&range(p, "Height", f.pixels.height as f64, 1.0, 1.0, 512.0));
        s.push_str(&format!(
            "{p}<ParamChoice name=\"Color Format\" T=\"STRING\" default=\"rgb\" value=\"{}\" storeChoices=\"0\"/>\n",
            xml_escape(&f.pixels.color_format)
        ));
        s.push_str(&format!(
            "{p}<ParamChoice name=\"Distribution\" T=\"INT32\" default=\"170\" value=\"{}\" storeChoices=\"0\"/>\n",
            f.pixels.distribution
        ));
        s.push_str(&range(p, "Gamma", f.pixels.gamma, 2.5, 1.0, 3.0));
        s.push_str(&format!("{i}\t\t\t\t</ParamFixturePixels>\n"));
        s.push_str(&format!("{i}\t\t\t</Params>\n"));
        s.push_str(&format!("{i}\t\t</Fixture>\n"));
        s.push_str(&format!("{i}\t</FixtureInstance>\n"));
        s.push_str(&format!("{i}</DmxSlice>\n"));
        s
    }
}

/// Editor guides. Arena writes these on every screen, and a Lumiverse without
/// them is not a shape Arena produces itself.
fn guides(i: &str) -> String {
    let mut s = format!("{i}<guides>\n");
    for t in [0, 1] {
        s.push_str(&format!(
            "{i}\t<ScreenGuide name=\"ScreenGuide\" type=\"{t}\">\n{i}\t\t<Params name=\"Params\">\n{i}\t\t\t<ParamPixels name=\"Image\"/>\n"
        ));
        s.push_str(&range(
            &format!("{i}\t\t\t"),
            "Opacity",
            0.25,
            0.25,
            0.0,
            1.0,
        ));
        s.push_str(&format!("{i}\t\t</Params>\n{i}\t</ScreenGuide>\n"));
    }
    s.push_str(&format!("{i}</guides>\n"));
    s
}

/// A DmxSlice's output block. Unlike a screen's it starts with Flip and has no
/// Opacity: a fixture's brightness comes from the pixels it samples.
fn slice_output_params(i: &str) -> String {
    let mut s = format!("{i}<Params name=\"Output\">\n");
    let p = format!("{i}\t");
    s.push_str(&format!(
        "{p}<Param name=\"Flip\" T=\"UINT8\" default=\"0\" value=\"0\"/>\n"
    ));
    for n in ["Brightness", "Contrast", "Red", "Green", "Blue"] {
        s.push_str(&range(&p, n, 0.0, 0.0, -1.0, 1.0));
    }
    s.push_str(&format!("{i}</Params>\n"));
    s
}

/// The colour block Arena writes on a screen.
fn color_params(i: &str) -> String {
    let mut s = format!("{i}<Params name=\"Output\">\n");
    let p = format!("{i}\t");
    s.push_str(&range(&p, "Opacity", 1.0, 1.0, 0.0, 1.0));
    for n in ["Brightness", "Contrast", "Red", "Green", "Blue"] {
        s.push_str(&range(&p, n, 0.0, 0.0, -1.0, 1.0));
    }
    s.push_str(&format!("{i}</Params>\n"));
    s
}

fn range(i: &str, name: &str, value: f64, default: f64, min: f64, max: f64) -> String {
    let v = trim_f64(value);
    let d = trim_f64(default);
    let lo = trim_f64(min);
    let hi = trim_f64(max);
    format!(
        "{i}<ParamRange name=\"{name}\" T=\"DOUBLE\" default=\"{d}\" value=\"{v}\">\n\
         {i}\t<PhaseSourceStatic name=\"PhaseSourceStatic\"/>\n\
         {i}\t<BehaviourDouble name=\"BehaviourDouble\"/>\n\
         {i}\t<ValueRange name=\"defaultRange\" min=\"{lo}\" max=\"{hi}\"/>\n\
         {i}\t<ValueRange name=\"minMax\" min=\"{lo}\" max=\"{hi}\"/>\n\
         {i}\t<ValueRange name=\"startStop\" min=\"{lo}\" max=\"{hi}\"/>\n\
         {i}</ParamRange>\n"
    )
}

fn rect_xml(i: &str, tag: &str, r: Rect) -> String {
    let mut s = format!("{i}<{tag} orientation=\"0\">\n");
    for (x, y) in [
        (r.x, r.y),
        (r.right(), r.y),
        (r.right(), r.bottom()),
        (r.x, r.bottom()),
    ] {
        s.push_str(&format!(
            "{i}\t<v x=\"{}\" y=\"{}\"/>\n",
            trim_f64(x),
            trim_f64(y)
        ));
    }
    s.push_str(&format!("{i}</{tag}>\n"));
    s
}

/// Whole numbers without a decimal point, as Arena writes them.
fn trim_f64(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// A stable instance id, so the same plan always produces the same file.
///
/// It must be a **valid RFC 4122 version 4 UUID**: Arena writes those, and an
/// id that only looks like 32 hex characters is not the same thing. The
/// version and variant nibbles are therefore forced, as a random generator
/// would.
fn instance_uuid(base: u64, n: usize) -> String {
    let mut a = base ^ 0x9e37_79b9_7f4a_7c15;
    let mut b = (n as u64).wrapping_add(0x1234_5678_9abc_def0);
    for _ in 0..4 {
        a = a.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        b = b.wrapping_mul(1_442_695_040_888_963_407).wrapping_add(a);
    }
    // Version 4 in the 13th hex digit, variant 10xx in the 17th.
    a = (a & 0xffff_ffff_ffff_0fff) | 0x0000_0000_0000_4000;
    b = (b & 0x3fff_ffff_ffff_ffff) | 0x8000_0000_0000_0000;
    format!("{a:016x}{b:016x}")
}

/// True for a well-formed version 4 UUID in Arena's 32-hex-digit spelling.
pub fn is_uuid_v4(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        && s.as_bytes()[12] == b'4'
        && matches!(s.as_bytes()[16], b'8' | b'9' | b'a' | b'b')
}

/// Highest `uniqueId` in the file, so generated ones continue after it.
/// Every `uniqueId` value in the file.
fn unique_ids(xml: &str) -> std::collections::BTreeSet<u64> {
    let mut ids = std::collections::BTreeSet::new();
    let mut rest = xml;
    while let Some(i) = rest.find("uniqueId=\"") {
        rest = &rest[i + 10..];
        let end = rest.find('"').unwrap_or(0);
        if let Ok(v) = rest[..end].parse::<u64>() {
            ids.insert(v);
        }
        rest = &rest[end..];
    }
    ids
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
