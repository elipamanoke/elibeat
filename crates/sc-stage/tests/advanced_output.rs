//! Parser checked against real Advanced Output presets written by
//! Resolume Arena 7.21.0 (rev 37521).
//!
//! `kosmos310126.xml` is a three-screen club setup (left / centre / right wall)
//! plus a virtual and an NDI screen; `playground_splash_2.xml` is a single
//! Syphon screen. Both are unmodified exports.

use sc_stage::AdvancedOutput;
use sc_stage::model::OutputDeviceKind;

const KOSMOS: &str = include_str!("fixtures/kosmos310126.xml");
const PLAYGROUND: &str = include_str!("fixtures/playground_splash_2.xml");

fn kosmos() -> AdvancedOutput {
    AdvancedOutput::parse(KOSMOS).expect("kosmos parses")
}

#[test]
fn reads_preset_header() {
    let ao = kosmos();
    assert_eq!(ao.preset_name.as_deref(), Some("kosmos310126"));
    let v = ao.version.expect("versionInfo present");
    assert_eq!(v.name, "Resolume Arena");
    assert_eq!((v.major, v.minor, v.micro, v.revision), (7, 21, 0, 37521));
    assert_eq!(ao.canvas, Some((4080.0, 1080.0)));
}

#[test]
fn reads_every_screen_with_its_output_device() {
    let ao = kosmos();
    let got: Vec<(&str, OutputDeviceKind, &str)> = ao
        .screens
        .iter()
        .map(|s| {
            let o = s.output.as_ref().expect("screen has an output device");
            (s.name.as_str(), o.kind.clone(), o.name.as_str())
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("links", OutputDeviceKind::Display, "Display 2"),
            ("mitte", OutputDeviceKind::Display, "Display 4"),
            ("Screen 4", OutputDeviceKind::Virtual, "Screen 4"),
            ("rechts", OutputDeviceKind::Display, "Display 3"),
            ("Screen 5", OutputDeviceKind::Ndi, "Screen 5"),
        ]
    );
    // Only the three walls are in the room; virtual and NDI feed other software.
    let physical: Vec<&str> = ao
        .screens
        .iter()
        .filter(|s| s.output.as_ref().is_some_and(|o| o.kind.is_physical()))
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(physical, vec!["links", "mitte", "rechts"]);
}

#[test]
fn slices_carry_their_canvas_region() {
    let ao = kosmos();
    // One slice per screen in this setup; each takes a different strip of the
    // 4080x1080 canvas. x ranges are what makes a left-to-right sweep possible.
    let got: Vec<(&str, f64, f64)> = ao
        .slices()
        .map(|s| {
            let b = s.canvas_bounds();
            (s.screen_name.as_str(), b.x, b.right())
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("links", 0.0, 1080.0),
            ("mitte", 1080.0, 3000.0),
            ("Screen 4", 1080.0, 3000.0), // same strip as "mitte", different output
            ("rechts", 3000.0, 4080.0),
            ("Screen 5", 0.0, 4080.0), // the whole canvas, for the stream
        ]
    );
    assert!(ao.slices().all(|s| s.enabled));
    assert!(ao.slices().all(|s| s.name == "Slice 1"));
}

#[test]
fn slice_ids_are_stable_handles() {
    let ao = kosmos();
    let ids: Vec<&str> = ao.slices().map(|s| s.unique_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "1763833319833",
            "1763833320030",
            "1763849695515",
            "1774113762588",
            "1774132866314"
        ]
    );
    // Screens have ids of their own.
    assert_eq!(ao.screens[0].unique_id, "1763833319832");
}

#[test]
fn keeps_input_source_raw() {
    let ao = kosmos();
    let got: Vec<Option<&str>> = ao.slices().map(|s| s.input_source.as_deref()).collect();
    // 0:1 = composition on the three walls; the other two pick something else.
    // The encoding is not documented, so it is not interpreted here.
    assert_eq!(
        got,
        vec![
            Some("0:1"),
            Some("0:1"),
            Some("1:1"),
            Some("0:1"),
            Some("3:1")
        ]
    );
}

#[test]
fn detects_which_slices_are_warped() {
    let ao = kosmos();
    let warped: Vec<(&str, bool)> = ao
        .slices()
        .map(|s| (s.screen_name.as_str(), s.is_warped()))
        .collect();
    // The two angled walls are keystoned, the rest sits square.
    assert_eq!(
        warped,
        vec![
            ("links", true),
            ("mitte", false),
            ("Screen 4", false),
            ("rechts", true),
            ("Screen 5", false),
        ]
    );
}

#[test]
fn reads_the_warp_grid() {
    let ao = kosmos();
    let w = ao
        .slices()
        .next()
        .unwrap()
        .warp
        .as_ref()
        .expect("links is warped");
    assert_eq!((w.control_width, w.control_height), (4, 4));
    assert_eq!(w.bezier.len(), 16);
    assert_eq!(w.homography_src.len(), 4);
    assert_eq!(w.homography_dst.len(), 4);
    // First destination corner of the left wall, as Arena wrote it.
    assert!((w.homography_dst[0].x - 488.47894287109375).abs() < 1e-9);
    assert!((w.homography_dst[0].y - 25.35125732421875).abs() < 1e-9);
}

#[test]
fn output_rect_is_the_place_on_the_screen() {
    let ao = kosmos();
    // "mitte" fills its 1920x1080 display; "rechts" sits inset and angled.
    let mitte = ao.slices().nth(1).unwrap().output_rect.bounds();
    assert_eq!(
        (mitte.x, mitte.y, mitte.w, mitte.h),
        (0.0, 0.0, 1920.0, 1080.0)
    );
    let rechts = ao.slices().nth(3).unwrap().output_rect.bounds();
    assert!(rechts.x > 337.0 && rechts.x < 338.0);
    assert!(rechts.w > 914.0 && rechts.w < 915.0);
}

#[test]
fn parses_a_single_screen_syphon_preset() {
    let ao = AdvancedOutput::parse(PLAYGROUND).expect("playground parses");
    assert_eq!(ao.preset_name.as_deref(), Some("_PLAYGROUND_SPLASH 2"));
    assert_eq!(ao.canvas, Some((1920.0, 1080.0)));
    assert_eq!(ao.screens.len(), 1);
    let sc = &ao.screens[0];
    assert_eq!(sc.name, "Screen 2");
    assert!(sc.enabled && !sc.hidden);
    assert_eq!(sc.output.as_ref().unwrap().kind, OutputDeviceKind::Syphon);
    assert_eq!(sc.slices.len(), 1);
    let b = sc.slices[0].canvas_bounds();
    assert_eq!((b.x, b.y, b.w, b.h), (0.0, 0.0, 1920.0, 1080.0));
    assert!(!sc.slices[0].is_warped());
}

#[test]
fn accepts_the_live_file_form_without_the_preset_wrapper() {
    // The live Preferences/AdvancedOutput.xml has ScreenSetup as its root and
    // no preset name. Strip the wrapper to get that shape.
    let inner_start = PLAYGROUND.find("<ScreenSetup").unwrap();
    let inner_end = PLAYGROUND.find("</XmlState>").unwrap();
    let live = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n{}",
        &PLAYGROUND[inner_start..inner_end]
    );
    let ao = AdvancedOutput::parse(&live).expect("live form parses");
    assert_eq!(ao.preset_name, None);
    assert_eq!(ao.screens.len(), 1);
    assert_eq!(ao.screens[0].name, "Screen 2");
}

#[test]
fn rejects_xml_that_is_not_an_advanced_output_file() {
    let err = AdvancedOutput::parse("<?xml version=\"1.0\"?><Composition/>");
    assert!(err.is_err());
}

#[test]
fn round_trips_through_json_for_the_ui() {
    // The UI gets the stage map as JSON. Geometry has to survive the trip;
    // exact float text is serde_json's business, so the comparison allows the
    // last bit to differ (observed: 994.3333740234375 comes back as …376).
    let ao = kosmos();
    let json = serde_json::to_string(&ao).unwrap();
    let back: AdvancedOutput = serde_json::from_str(&json).unwrap();

    assert_eq!(ao.preset_name, back.preset_name);
    assert_eq!(ao.canvas, back.canvas);
    assert_eq!(ao.screens.len(), back.screens.len());
    for (a, b) in ao.screens.iter().zip(&back.screens) {
        assert_eq!(
            (&a.name, &a.unique_id, a.enabled),
            (&b.name, &b.unique_id, b.enabled)
        );
        assert_eq!(a.output, b.output);
        assert_eq!(a.slices.len(), b.slices.len());
        for (x, y) in a.slices.iter().zip(&b.slices) {
            assert_eq!(
                (&x.name, &x.unique_id, &x.input_source),
                (&y.name, &y.unique_id, &y.input_source)
            );
            assert_eq!(x.is_warped(), y.is_warped());
            let (p, q) = (x.canvas_bounds(), y.canvas_bounds());
            assert!((p.x - q.x).abs() < 1e-6 && (p.w - q.w).abs() < 1e-6);
            let wa = x.warp.as_ref().unwrap();
            let wb = y.warp.as_ref().unwrap();
            assert_eq!(wa.bezier.len(), wb.bezier.len());
            for (u, v) in wa.bezier.iter().zip(&wb.bezier) {
                assert!((u.x - v.x).abs() < 1e-6 && (u.y - v.y).abs() < 1e-6);
            }
        }
    }
}
