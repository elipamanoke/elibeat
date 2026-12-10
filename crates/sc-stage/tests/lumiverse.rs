//! Reading a DMX Lumiverse out of the Advanced Output.
//!
//! `kosmos_lumiverse.xml` is the club preset with a Lumiverse added by hand in
//! Arena 7.29.0 (rev 33052): two 16-pixel RGB fixtures on start channels 1 and
//! 49, sampling two strips at the bottom of the canvas. Everything asserted
//! here was read off that file, not off documentation.

use sc_stage::stage::ElementKind;
use sc_stage::{AdvancedOutput, StageMap};

const LUMI: &str = include_str!("fixtures/kosmos_lumiverse.xml");
const PLAIN: &str = include_str!("fixtures/kosmos310126.xml");

fn parsed() -> AdvancedOutput {
    AdvancedOutput::parse(LUMI).expect("preset with a Lumiverse parses")
}

#[test]
fn a_lumiverse_is_read_next_to_the_video_screens() {
    let ao = parsed();
    // The video side is untouched by the Lumiverse.
    assert_eq!(ao.screens.len(), 5);
    assert_eq!(
        ao.screens
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["links", "mitte", "Screen 4", "rechts", "Screen 5"]
    );
    assert_eq!(ao.dmx_screens.len(), 1);
    let d = &ao.dmx_screens[0];
    assert_eq!(d.name, "Lumiverse 1");
    assert_eq!(d.unique_id, "1796928321498");
    assert_eq!(d.lumiverse_id, Some(0));
    assert!(d.enabled && !d.hidden);
    // Both on by default in Arena, and both written into the file.
    assert!(d.auto_span && d.align_output);
}

#[test]
fn fixtures_carry_their_pixel_block_and_start_channel() {
    let ao = parsed();
    let d = &ao.dmx_screens[0];
    assert_eq!(d.slices.len(), 2);

    let first = &d.slices[0];
    assert_eq!(first.name, "1 - 48 LED 16");
    assert_eq!(first.start_channel, 1);
    assert_eq!(
        first.fixture_uuid.as_deref(),
        Some("83d2b59141554bccb1e9632080f11aa7")
    );
    assert_eq!(
        first.instance_uuid.as_deref(),
        Some("54dadb75a05947f08dfcd82a91195e27")
    );
    let px = first.pixels.as_ref().expect("pixel block");
    assert_eq!((px.width, px.height), (16, 1));
    assert_eq!(px.color_format, "rgb");
    assert_eq!(px.distribution, 170);
    assert!((px.gamma - 2.5).abs() < 1e-9);
    assert_eq!(px.channels_per_pixel(), 3);
    assert_eq!(px.channels(), 48);

    let second = &d.slices[1];
    assert_eq!(second.start_channel, 49);
    // Same definition, own instance.
    assert_eq!(second.fixture_uuid, first.fixture_uuid);
    assert_ne!(second.instance_uuid, first.instance_uuid);
}

#[test]
fn a_fixture_samples_a_region_of_the_canvas() {
    let ao = parsed();
    let d = &ao.dmx_screens[0];
    let a = d.slices[0].canvas_bounds();
    let b = d.slices[1].canvas_bounds();
    // Two 512x32 strips along the bottom edge, 16 pixels of 32x32 each.
    assert_eq!((a.x, a.y, a.w, a.h), (0.0, 1048.0, 512.0, 32.0));
    assert_eq!((b.x, b.y, b.w, b.h), (1080.0, 1048.0, 512.0, 32.0));
}

#[test]
fn the_lumiverse_knows_where_it_sends() {
    let ao = parsed();
    let o = ao.dmx_screens[0].output.as_ref().expect("DMX output");
    assert_eq!(o.name, "Lumiverse");
    assert_eq!(o.device_id, "Lumiverse");
    assert_eq!(o.framerate, Some(30.0));
    assert_eq!(o.delay, Some(40.0));
    assert_eq!(o.subnet, Some(0));
    assert_eq!(o.universe, Some(0));
    // No Art-Net target configured yet in this export.
    assert_eq!(o.target_ip.as_deref(), Some("TT_DISABLED"));
}

#[test]
fn channels_past_512_land_in_the_next_universe() {
    // Resolume's own rule: a fixture that would cross the boundary starts in
    // the next universe. Checked on the addresses, not on a guess.
    let ao = parsed();
    let d = &ao.dmx_screens[0];
    assert_eq!(d.slices[0].universe_offset_and_address(), (0, 1));
    assert_eq!(d.slices[1].universe_offset_and_address(), (0, 49));

    let mut far = d.slices[0].clone();
    far.start_channel = 513;
    assert_eq!(far.universe_offset_and_address(), (1, 1));
    far.start_channel = 1025;
    assert_eq!(far.universe_offset_and_address(), (2, 1));
    far.start_channel = 512;
    assert_eq!(far.universe_offset_and_address(), (0, 512));
}

#[test]
fn lumiverse_fixtures_become_stage_elements() {
    let ao = parsed();
    let map = StageMap::from_advanced_output(&ao);
    // Five video slices plus two lamps.
    assert_eq!(map.elements.len(), 7);
    let lamps: Vec<&sc_stage::Element> = map
        .elements
        .iter()
        .filter(|e| matches!(e.kind, ElementKind::Fixture { .. }))
        .collect();
    assert_eq!(lamps.len(), 2);
    assert_eq!(lamps[0].label, "Lumiverse 1 / 1 - 48 LED 16");
    match &lamps[0].kind {
        ElementKind::Fixture {
            universe,
            address,
            channels,
            pixels,
            color_format,
        } => {
            assert_eq!((*universe, *address, *channels), (0, 1, 48));
            assert_eq!(*pixels, Some((16, 1)));
            assert_eq!(color_format.as_deref(), Some("rgb"));
        }
        other => panic!("expected a fixture, got {other:?}"),
    }
    match &lamps[1].kind {
        ElementKind::Fixture { address, .. } => assert_eq!(*address, 49),
        other => panic!("expected a fixture, got {other:?}"),
    }
    // A lamp keeps the canvas region it takes its colours from.
    assert_eq!(lamps[0].bounds.x, 0.0);
    assert_eq!(lamps[0].bounds.w, 512.0);
    // Lamps are in the room, so they belong to the stage group. In this export
    // every video screen runs on a virtual or NDI output (it was written on a
    // machine with no projectors attached), so the stage is the two lamps and
    // nothing else: what reaches the room is decided by the output device, not
    // by the screen's name.
    let mut m = map.clone();
    m.apply_auto_groups();
    let stage: Vec<&str> = m
        .members_of("Bühne")
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(
        stage,
        vec![
            "Lumiverse 1 / 1 - 48 LED 16",
            "Lumiverse 1 / 49 - 96 LED 16"
        ]
    );
}

#[test]
fn a_preset_without_a_lumiverse_simply_has_none() {
    let ao = AdvancedOutput::parse(PLAIN).unwrap();
    assert!(ao.dmx_screens.is_empty());
    assert_eq!(ao.screens.len(), 5);
}

#[test]
fn the_canvas_value_is_taken_as_written_even_when_slices_reach_past_it() {
    // This export was written on a machine whose composition is 1920x1080
    // while the slices still address the club's 4080-wide canvas. The parser
    // reports both as they stand instead of correcting one of them.
    let ao = parsed();
    assert_eq!(ao.canvas, Some((1920.0, 1080.0)));
    let widest = ao
        .slices()
        .map(|s| s.canvas_bounds().right())
        .fold(0.0_f64, f64::max);
    assert_eq!(widest, 4080.0);
}
