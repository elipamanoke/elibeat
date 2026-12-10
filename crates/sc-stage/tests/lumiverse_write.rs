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
    // The club's own 16-pixel definition, so only the name is at issue here.
    let plan = LumiversePlan {
        name: "Lumiverse 1".into(),
        ..LumiversePlan::strip("x", FIXTURE_UUID, led16(), 1, StripLayout::default(), 1)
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

// ---------------------------------------------------------------------------
// Arena 7.29 crashed in its render thread on the first generated file. Two
// structural mistakes caused it, and a value mistake made it worse:
//   * the DmxScreen had no <guides>
//   * the DmxSlice carried a screen's Output block (Opacity) instead of its
//     own (Flip)
//   * the pixel block contradicted the fixture definition the UUID points at
// The first two are caught by comparing the generated element tree against the
// one Arena itself wrote; the third is refused outright.

/// Element tree of an XML fragment: tag plus its `name` attribute, indented by
/// depth. Values are ignored, shape is not.
fn skeleton(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let bytes = xml.as_bytes();
    let mut i = 0;
    while let Some(start) = xml[i..].find('<') {
        let start = i + start;
        let Some(end) = xml[start..].find('>') else {
            break;
        };
        let end = start + end;
        let tag = &xml[start + 1..end];
        i = end + 1;
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if tag.starts_with('/') {
            depth = depth.saturating_sub(1);
            continue;
        }
        let name_of = |t: &str| {
            t.split_once("name=\"")
                .and_then(|(_, r)| r.split_once('"').map(|(v, _)| v.to_string()))
        };
        let el = tag.split_whitespace().next().unwrap_or("").to_string();
        let label = match name_of(tag) {
            Some(n) => format!("{}{el}[{n}]", "  ".repeat(depth)),
            None => format!("{}{el}", "  ".repeat(depth)),
        };
        out.push(label);
        let self_closing = bytes[end - 1] == b'/';
        if !self_closing {
            depth += 1;
        }
    }
    out
}

fn dmx_screen_fragment(xml: &str, from: usize) -> &str {
    let start = xml[from..].find("<DmxScreen").map(|i| from + i).unwrap();
    let end = xml[start..]
        .find("</DmxScreen>")
        .map(|i| start + i)
        .unwrap()
        + "</DmxScreen>".len();
    &xml[start..end]
}

#[test]
fn a_generated_lumiverse_has_the_same_shape_arena_writes() {
    // Rebuild the club's own hand-made Lumiverse: two 16-pixel RGB fixtures on
    // channels 1 and 49, sampling two 512x32 strips.
    let mut plan = LumiversePlan::strip(
        "Lumiverse 1",
        FIXTURE_UUID,
        led16(),
        2,
        StripLayout {
            origin_x: 0.0,
            origin_y: 1048.0,
            cell: 32.0,
            gap: 568.0,
        },
        1,
    );
    plan.lumiverse_id = 0;

    let generated = plan.to_xml("\t\t\t");
    let theirs = dmx_screen_fragment(LUMI, 0).to_string();

    let a = skeleton(&theirs);
    let b = skeleton(&generated);
    assert_eq!(
        a,
        b,
        "generated Lumiverse differs in shape from the one Arena wrote:\n{}",
        a.iter()
            .zip(&b)
            .filter(|(x, y)| x != y)
            .map(|(x, y)| format!("  arena: {x}\n  ours:  {y}"))
            .take(6)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn the_rects_of_a_rebuilt_lumiverse_match_the_hand_made_one() {
    let plan = LumiversePlan::strip(
        "Lumiverse 1",
        FIXTURE_UUID,
        led16(),
        2,
        StripLayout {
            origin_x: 0.0,
            origin_y: 1048.0,
            cell: 32.0,
            gap: 568.0,
        },
        1,
    );
    // Same strips the club placed by hand: 0..512 and 1080..1592 at y 1048.
    assert_eq!(
        plan.fixtures
            .iter()
            .map(|f| (f.rect.x, f.rect.y, f.rect.w, f.rect.h))
            .collect::<Vec<_>>(),
        vec![(0.0, 1048.0, 512.0, 32.0), (1080.0, 1048.0, 512.0, 32.0)]
    );
    assert_eq!(plan.fixtures[1].start_channel, 49);
}

#[test]
fn a_pixel_block_that_contradicts_the_fixture_definition_is_refused() {
    // What crashed Arena: pointing at the 16-pixel definition while writing a
    // 1x1 block. The preset already contains that fixture, so we can tell.
    let plan = LumiversePlan::strip(
        "SYNC CORE Licht",
        FIXTURE_UUID,
        single(),
        4,
        StripLayout::default(),
        97,
    );
    match plan.inject(LUMI) {
        Err(InjectError::PixelBlockMismatch {
            uuid,
            have_w,
            want_w,
            ..
        }) => {
            assert_eq!(uuid, FIXTURE_UUID);
            assert_eq!((have_w, want_w), (16, 1));
        }
        other => panic!("expected the mismatch to be refused, got {other:?}"),
    }
    // With the right block it goes in.
    let ok = LumiversePlan::strip(
        "SYNC CORE Licht",
        FIXTURE_UUID,
        led16(),
        4,
        StripLayout {
            origin_x: 0.0,
            origin_y: 1080.0,
            cell: 32.0,
            gap: 32.0,
        },
        97,
    );
    let out = ok.inject(LUMI).expect("matching block injects");
    let ao = AdvancedOutput::parse(&out).unwrap();
    assert_eq!(ao.dmx_screens.len(), 2);
    assert_eq!(ao.dmx_screens[1].slices.len(), 4);
    assert_eq!(ao.dmx_screens[1].slices[0].start_channel, 97);
    assert_eq!(ao.dmx_screens[1].slices[1].start_channel, 145);
}

#[test]
fn an_unknown_fixture_uuid_is_not_second_guessed() {
    // Nothing in the preset says what that definition looks like, so the plan
    // is taken as given.
    let plan = LumiversePlan::strip(
        "Neu",
        "ffffffffffffffffffffffffffffffff",
        single(),
        1,
        StripLayout::default(),
        1,
    );
    assert!(plan.inject(LUMI).is_ok());
}

#[test]
fn a_second_lumiverse_gets_its_own_id_and_output_device() {
    // Arena identifies a Lumiverse by LumiverseId and its DMX output by
    // deviceId. The club's preset already uses id 0 and device "Lumiverse";
    // a plan dropped in next to it must not claim the same identity.
    let plan = LumiversePlan::strip(
        "SYNC CORE Licht",
        FIXTURE_UUID,
        led16(),
        2,
        StripLayout::default(),
        97,
    );
    assert_eq!(plan.lumiverse_id, 0);
    assert_eq!(plan.device_id(), "Lumiverse");

    let ao = AdvancedOutput::parse(&plan.inject(LUMI).unwrap()).unwrap();
    assert_eq!(ao.dmx_screens.len(), 2);
    let ids: Vec<Option<i32>> = ao.dmx_screens.iter().map(|d| d.lumiverse_id).collect();
    assert_eq!(ids, vec![Some(0), Some(1)]);
    let devs: Vec<&str> = ao
        .dmx_screens
        .iter()
        .map(|d| d.output.as_ref().unwrap().device_id.as_str())
        .collect();
    assert_eq!(devs, vec!["Lumiverse", "Lumiverse 2"]);
}

#[test]
fn the_only_lumiverse_in_a_preset_keeps_id_zero_and_the_plain_device_name() {
    // Into a preset without any Lumiverse, the generated one is the first, so
    // it looks exactly like the one Arena creates itself.
    let plan = LumiversePlan::strip(
        "SYNC CORE Licht",
        FIXTURE_UUID,
        led16(),
        2,
        StripLayout::default(),
        1,
    );
    let ao = AdvancedOutput::parse(&plan.inject(PLAIN).unwrap()).unwrap();
    assert_eq!(ao.dmx_screens.len(), 1);
    assert_eq!(ao.dmx_screens[0].lumiverse_id, Some(0));
    assert_eq!(
        ao.dmx_screens[0].output.as_ref().unwrap().device_id,
        "Lumiverse"
    );
}

#[test]
fn with_the_same_ids_the_generator_reproduces_arenas_own_file_byte_for_byte() {
    // The strongest check available without Arena: feed the generator the ids
    // from the club's hand-made Lumiverse and the output must be that block,
    // character for character. Anything left over in whitespace, attribute
    // order or element shape shows up here instead of in a crash report.
    let px = led16();
    let mk = |name: &str, uid: u64, inst: &str, ch: u32, x: f64| sc_stage::LumiverseFixture {
        name: name.into(),
        unique_id: Some(uid),
        instance_uuid: Some(inst.into()),
        fixture_uuid: FIXTURE_UUID.into(),
        start_channel: ch,
        rect: Rect {
            x,
            y: 1048.0,
            w: 512.0,
            h: 32.0,
        },
        pixels: px.clone(),
    };
    let plan = LumiversePlan {
        name: "Lumiverse 1".into(),
        lumiverse_id: 0,
        unique_id: Some(1_796_928_321_498),
        id_hash: Some(6_362_816_615_335_067_648),
        fixtures: vec![
            mk(
                "1 - 48 LED 16",
                1_796_928_321_519,
                "54dadb75a05947f08dfcd82a91195e27",
                1,
                0.0,
            ),
            mk(
                "49 - 96 LED 16",
                1_796_928_321_550,
                "4fbf02dda3844d0b9b324f901dc805b0",
                49,
                1080.0,
            ),
        ],
        ..Default::default()
    };

    let theirs = dmx_screen_fragment(LUMI, 0).to_string();
    let ours = plan.to_xml("\t\t\t");
    let ours = ours.trim_end_matches('\n').trim_start_matches(['\t']);
    let theirs_trimmed = theirs.trim_start_matches(['\t']);
    if ours != theirs_trimmed {
        let at = ours
            .char_indices()
            .zip(theirs_trimmed.char_indices())
            .find(|((_, a), (_, b))| a != b)
            .map(|((i, _), _)| i)
            .unwrap_or(ours.len().min(theirs_trimmed.len()));
        let lo = at.saturating_sub(80);
        panic!(
            "generated Lumiverse differs from Arena's at byte {at}\n  arena: {:?}\n  ours : {:?}",
            &theirs_trimmed[lo..(at + 80).min(theirs_trimmed.len())],
            &ours[lo..(at + 80).min(ours.len())]
        );
    }
}

#[test]
fn generated_instance_ids_are_valid_uuid_v4_like_arenas_own() {
    // Arena's instance ids are real version 4 UUIDs. Ours used to be 32 hex
    // digits with an invalid version nibble, which is not the same thing and
    // is the likeliest reason Arena's render thread dereferenced a null
    // fixture instance.
    let plan = LumiversePlan::strip("L", FIXTURE_UUID, led16(), 6, StripLayout::default(), 1);
    let xml = plan.to_xml("");
    let ids: Vec<&str> = xml
        .match_indices("<Fixture name=\"Fixture\" uuid=\"")
        .map(|(i, m)| &xml[i + m.len()..i + m.len() + 32])
        .collect();
    assert_eq!(ids.len(), 6);
    for id in ids {
        assert!(
            sc_stage::lumiverse::is_uuid_v4(id),
            "{id} is not a valid UUID v4"
        );
    }
    for known in [
        "54dadb75a05947f08dfcd82a91195e27",
        "4fbf02dda3844d0b9b324f901dc805b0",
        FIXTURE_UUID,
    ] {
        assert!(
            sc_stage::lumiverse::is_uuid_v4(known),
            "{known} should be accepted"
        );
    }
    assert!(!sc_stage::lumiverse::is_uuid_v4(
        "4b0bee2c28d4d971c583892c62099fca"
    ));
}

#[test]
fn adding_to_an_existing_lumiverse_touches_nothing_else_in_the_file() {
    // The safe path: Arena made the Lumiverse and its output device, we only
    // add slices. Proof that nothing else moved: cut the inserted run of bytes
    // out of the result and the original file must be back, exactly.
    let plan = LumiversePlan::strip(
        "ignored",
        FIXTURE_UUID,
        led16(),
        2,
        StripLayout {
            origin_y: 1100.0,
            ..Default::default()
        },
        97,
    );
    let out = plan.add_to_lumiverse(LUMI, "Lumiverse 1").unwrap();
    assert!(out.len() > LUMI.len(), "slices were added");

    let head = out
        .bytes()
        .zip(LUMI.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let tail = out
        .bytes()
        .rev()
        .zip(LUMI.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count()
        // The inserted text can start with the same bytes the original has at
        // that point, so prefix and suffix must not be allowed to overlap.
        .min(LUMI.len() - head);
    let inserted = &out[head..out.len() - tail];
    let rebuilt = format!("{}{}", &out[..head], &out[out.len() - tail..]);
    assert!(
        rebuilt == LUMI,
        "everything outside the inserted block must be byte for byte the original \
         (rebuilt {} bytes vs original {})",
        rebuilt.len(),
        LUMI.len()
    );
    assert_eq!(inserted.matches("<DmxSlice").count(), 2);
    assert!(!inserted.contains("<DmxScreen"), "no second Lumiverse");
    assert!(!inserted.contains("OutputDevice"), "no new output device");
}

#[test]
fn added_slices_land_in_the_lumiverse_and_continue_arenas_id_range() {
    let plan = LumiversePlan::strip(
        "ignored",
        FIXTURE_UUID,
        led16(),
        2,
        StripLayout {
            origin_y: 1100.0,
            ..Default::default()
        },
        97,
    );
    let out = plan.add_to_lumiverse(LUMI, "Lumiverse 1").unwrap();
    let parsed = sc_stage::AdvancedOutput::parse(&out).unwrap();
    let lumi = &parsed.dmx_screens[0];
    assert_eq!(lumi.slices.len(), 4, "two existing plus two added");
    assert_eq!(parsed.dmx_screens.len(), 1, "no second Lumiverse");
    assert_eq!(
        out.matches("<OutputDeviceDmx").count(),
        1,
        "no second device"
    );

    // Ids must be unique and above everything Arena already wrote.
    let mut ids: Vec<&str> = out
        .match_indices("uniqueId=\"")
        .map(|(i, m)| {
            let r = &out[i + m.len()..];
            &r[..r.find('"').unwrap()]
        })
        .collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "uniqueIds must stay unique");
    assert_eq!(lumi.slices[2].start_channel, 97);
    assert_eq!(lumi.slices[3].start_channel, 145);
}

#[test]
fn adding_to_a_lumiverse_that_is_not_there_is_an_error_with_instructions() {
    let plan = LumiversePlan::strip("L", FIXTURE_UUID, led16(), 1, StripLayout::default(), 1);
    let err = plan.add_to_lumiverse(PLAIN, "Lumiverse 7").unwrap_err();
    assert!(matches!(err, InjectError::NoSuchLumiverse(_)));
    assert!(err.to_string().contains("create it in Arena first"));
}

/// The doc of `add_to_lumiverse` says the slice ids it writes are checked.
/// A plan that brings its own id (one read back from a file, say) must not
/// write a second slice with an id the preset already has.
#[test]
fn adding_a_slice_with_an_id_the_preset_already_has_is_refused() {
    let mut plan = LumiversePlan::strip(
        "ignored",
        FIXTURE_UUID,
        led16(),
        1,
        StripLayout {
            origin_y: 1100.0,
            ..Default::default()
        },
        97,
    );
    plan.fixtures[0].unique_id = Some(1_763_833_319_832);
    assert!(LUMI.contains("uniqueId=\"1763833319832\""));
    let r = plan.add_to_lumiverse(LUMI, "Lumiverse 1");
    assert!(
        matches!(r, Err(InjectError::IdTaken(1_763_833_319_832))),
        "{r:?}"
    );
}

/// Two Lumiverses with the same name: which one was meant cannot be told, so
/// the slices go into neither.
#[test]
fn adding_to_a_name_two_lumiverses_share_is_refused() {
    let start = LUMI.find("<DmxScreen").unwrap();
    let line = LUMI[..start].rfind('\n').unwrap() + 1;
    let end = LUMI[start..].find("</DmxScreen>").unwrap() + start + "</DmxScreen>".len();
    let end = LUMI[end..].find('\n').unwrap() + end + 1;
    let two = format!("{}{}{}", &LUMI[..end], &LUMI[line..end], &LUMI[end..]);
    assert_eq!(two.matches("<DmxScreen name=\"Lumiverse 1\"").count(), 2);
    let plan = LumiversePlan::strip("L", FIXTURE_UUID, led16(), 1, StripLayout::default(), 97);
    let r = plan.add_to_lumiverse(&two, "Lumiverse 1");
    assert!(
        matches!(r, Err(InjectError::AmbiguousLumiverse(ref n)) if n == "Lumiverse 1"),
        "{r:?}"
    );
}
