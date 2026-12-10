//! Generating a Lumiverse and putting it into a real preset.
//!
//! The test for "the video output stays as it was" is literal here: the
//! generated file must be the original file with one block inserted and not a
//! byte changed anywhere else. What the generator writes is then read back by
//! this crate's own parser, so the shape is checked end to end.

use sc_stage::lumiverse::{InjectError, LumiversePlan, StripLayout};
use sc_stage::model::PixelBlock;
use sc_stage::stage::{Element, ElementKind};
use sc_stage::{AdvancedOutput, Rect, StageMap};

const PLAIN: &str = include_str!("fixtures/kosmos310126.xml");
const LUMI: &str = include_str!("fixtures/kosmos_lumiverse.xml");

/// The fixture definition the club already has in its Fixture Editor library,
/// taken from their own export: 16 pixels, RGB.
const FIXTURE_UUID: &str = "83d2b59141554bccb1e9632080f11aa7";

fn led16() -> PixelBlock {
    PixelBlock {
        width: 16,
        height: 1,
        color_format: "rgb".into(),
        distribution: 170,
        gamma: 2.5,
    }
}

/// One pixel, RGB: a wash or a PAR.
fn single() -> PixelBlock {
    PixelBlock {
        width: 1,
        height: 1,
        color_format: "rgb".into(),
        distribution: 170,
        gamma: 2.5,
    }
}

#[test]
fn a_strip_addresses_its_fixtures_consecutively() {
    let plan = LumiversePlan::strip(
        "Wash Reihe",
        FIXTURE_UUID,
        single(),
        20,
        StripLayout::default(),
        1,
    );
    assert_eq!(plan.fixtures.len(), 20);
    // 3 channels each: 1, 4, 7, …
    assert_eq!(plan.fixtures[0].start_channel, 1);
    assert_eq!(plan.fixtures[1].start_channel, 4);
    assert_eq!(plan.fixtures[19].start_channel, 58);
    assert_eq!(plan.fixtures[0].name, "1 - 3");
    // Cells of 32 px with a 32 px gap.
    assert_eq!(
        plan.fixtures[0].rect,
        Rect {
            x: 0.0,
            y: 0.0,
            w: 32.0,
            h: 32.0
        }
    );
    assert_eq!(plan.fixtures[1].rect.x, 64.0);
    let e = plan.extent();
    assert_eq!(
        (e.x, e.y, e.w, e.h),
        (0.0, 0.0, 20.0 * 32.0 + 19.0 * 32.0, 32.0)
    );
}

#[test]
fn a_16_pixel_fixture_gets_the_same_strip_size_arena_writes_by_hand() {
    let plan = LumiversePlan::strip("LED", FIXTURE_UUID, led16(), 2, StripLayout::default(), 1);
    // 16 pixels at 32 px per cell is 512x32, exactly what the hand-made
    // Lumiverse in the club's own preset uses.
    assert_eq!(plan.fixtures[0].rect.w, 512.0);
    assert_eq!(plan.fixtures[0].rect.h, 32.0);
    assert_eq!(plan.fixtures[1].start_channel, 49);
}

#[test]
fn injecting_leaves_every_other_byte_of_the_preset_alone() {
    let plan = LumiversePlan::strip(
        "SYNC CORE Licht",
        FIXTURE_UUID,
        single(),
        4,
        StripLayout {
            origin_x: 0.0,
            origin_y: 1080.0,
            cell: 32.0,
            gap: 32.0,
        },
        1,
    );
    let out = plan.inject(PLAIN).expect("injects");
    assert!(out.len() > PLAIN.len());

    // Remove the inserted block again and the original must be back, byte for
    // byte: the video screens, their warps and their outputs are untouched.
    let start = out.find("\t\t\t<DmxScreen").expect("block present");
    let end = out.find("</DmxScreen>\n").expect("block closed") + "</DmxScreen>\n".len();
    let mut rebuilt = String::new();
    rebuilt.push_str(&out[..start]);
    rebuilt.push_str(&out[end..]);
    if rebuilt != PLAIN {
        let at = rebuilt
            .char_indices()
            .zip(PLAIN.char_indices())
            .find(|((_, a), (_, b))| a != b)
            .map(|((i, _), _)| i)
            .unwrap_or(rebuilt.len().min(PLAIN.len()));
        let lo = at.saturating_sub(60);
        panic!(
            "differs at byte {at}\n  rebuilt: {:?}\n original: {:?}",
            &rebuilt[lo..(at + 60).min(rebuilt.len())],
            &PLAIN[lo..(at + 60).min(PLAIN.len())]
        );
    }
}

#[test]
fn what_is_written_reads_back_the_way_it_was_planned() {
    let layout = StripLayout {
        origin_x: 0.0,
        origin_y: 1080.0,
        cell: 32.0,
        gap: 16.0,
    };
    let plan = LumiversePlan::strip("SYNC CORE Licht", FIXTURE_UUID, single(), 3, layout, 10);
    let out = plan.inject(PLAIN).unwrap();

    let ao = AdvancedOutput::parse(&out).expect("generated preset parses");
    // The video side is still exactly five screens.
    assert_eq!(ao.screens.len(), 5);
    assert_eq!(ao.dmx_screens.len(), 1);

    let d = &ao.dmx_screens[0];
    assert_eq!(d.name, "SYNC CORE Licht");
    assert_eq!(d.lumiverse_id, Some(0));
    assert!(d.enabled && !d.hidden && d.auto_span && d.align_output);
    assert_eq!(d.slices.len(), 3);

    let s0 = &d.slices[0];
    assert_eq!(s0.start_channel, 10);
    assert_eq!(s0.fixture_uuid.as_deref(), Some(FIXTURE_UUID));
    assert!(s0.instance_uuid.as_ref().is_some_and(|u| u.len() == 32));
    let px = s0.pixels.as_ref().unwrap();
    assert_eq!((px.width, px.height), (1, 1));
    assert_eq!(px.color_format, "rgb");
    assert_eq!(px.distribution, 170);
    assert!((px.gamma - 2.5).abs() < 1e-9);
    let r = s0.canvas_bounds();
    assert_eq!((r.x, r.y, r.w, r.h), (0.0, 1080.0, 32.0, 32.0));
    assert_eq!(d.slices[1].canvas_bounds().x, 48.0);
    assert_eq!(d.slices[1].start_channel, 13);

    let o = d.output.as_ref().unwrap();
    assert_eq!(o.framerate, Some(30.0));
    assert_eq!(o.delay, Some(40.0));
    assert_eq!(o.subnet, Some(0));
    assert_eq!(o.universe, Some(0));
    assert_eq!(o.target_ip.as_deref(), Some("TT_DISABLED"));
}

#[test]
fn generated_fixtures_become_stage_elements_with_their_dmx_address() {
    let plan = LumiversePlan::strip(
        "Licht",
        FIXTURE_UUID,
        single(),
        3,
        StripLayout::default(),
        1,
    );
    let out = plan.inject(PLAIN).unwrap();
    let ao = AdvancedOutput::parse(&out).unwrap();
    let map = StageMap::from_advanced_output(&ao);
    let lamps: Vec<(u16, u16, u16)> = map
        .elements
        .iter()
        .filter_map(|e| match &e.kind {
            ElementKind::Fixture {
                universe,
                address,
                channels,
                ..
            } => Some((*universe, *address, *channels)),
            _ => None,
        })
        .collect();
    assert_eq!(lamps, vec![(0, 1, 3), (0, 4, 3), (0, 7, 3)]);
}

#[test]
fn a_plan_keeps_addresses_that_are_already_fixed() {
    // The patch exists, Resolume has to fit around it: a lamp on universe 1,
    // address 20 sits at Lumiverse channel 512 + 20.
    let elements = [
        Element::fixture("a", "Wash 1", sc_stage::Vec3::new(0.0, 0.0, 3.0), 0, 5, 3),
        Element::fixture("b", "Wash 2", sc_stage::Vec3::new(1.0, 0.0, 3.0), 1, 20, 3),
    ];
    let refs: Vec<&Element> = elements.iter().collect();
    let plan = LumiversePlan::from_elements(
        "Patch",
        FIXTURE_UUID,
        single(),
        &refs,
        StripLayout::default(),
    );
    assert_eq!(plan.fixtures[0].start_channel, 5);
    assert_eq!(plan.fixtures[1].start_channel, 532);
    assert_eq!(plan.fixtures[1].name, "Wash 2");

    // And it comes back out of the file on universe 1 again.
    let ao = AdvancedOutput::parse(&plan.inject(PLAIN).unwrap()).unwrap();
    let got: Vec<(u16, u16)> = ao.dmx_screens[0]
        .slices
        .iter()
        .map(|s| s.universe_offset_and_address())
        .collect();
    assert_eq!(got, vec![(0, 5), (1, 20)]);
}

#[test]
fn a_second_lumiverse_with_the_same_name_is_refused() {
    let plan = LumiversePlan {
        name: "Lumiverse 1".into(),
        ..LumiversePlan::strip("x", FIXTURE_UUID, single(), 1, StripLayout::default(), 1)
    };
    // The club preset already has one called "Lumiverse 1".
    assert_eq!(
        plan.inject(LUMI),
        Err(InjectError::Duplicate("Lumiverse 1".into()))
    );
    // A different name goes in next to it.
    let other = LumiversePlan {
        name: "SYNC CORE Licht".into(),
        ..plan
    };
    let ao = AdvancedOutput::parse(&other.inject(LUMI).unwrap()).unwrap();
    assert_eq!(ao.dmx_screens.len(), 2);
    assert_eq!(
        ao.dmx_screens
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Lumiverse 1", "SYNC CORE Licht"]
    );
}

#[test]
fn a_file_that_is_not_a_preset_is_refused() {
    let plan = LumiversePlan::strip("x", FIXTURE_UUID, single(), 1, StripLayout::default(), 1);
    assert_eq!(plan.inject("<Composition/>"), Err(InjectError::NoScreens));
}

#[test]
fn the_same_plan_always_produces_the_same_file() {
    // Reproducible output matters: a preset regenerated before a show should
    // not differ from the one that was tested the night before.
    let plan = LumiversePlan::strip(
        "Licht",
        FIXTURE_UUID,
        single(),
        5,
        StripLayout::default(),
        1,
    );
    assert_eq!(plan.inject(PLAIN).unwrap(), plan.inject(PLAIN).unwrap());
}
