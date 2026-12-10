//! Room placement, fixture lines and reusable stage profiles.
//!
//! The rig in these tests is the real club setup (`kosmos310126.xml`): three
//! walls on a 4080x1080 canvas, plus a virtual and an NDI screen. The room is
//! made up but plausible: 12 m wide, 18 m deep, 4.2 m high.

use sc_stage::AdvancedOutput;
use sc_stage::pattern::{Pattern, StepUnit};
use sc_stage::profile::{ElementKey, StageProfile};
use sc_stage::room::{FixtureLine, Placement, Point2, Room, Vec3, Wall};
use sc_stage::stage::{Group, GroupOrder, Selector, StageMap};

const KOSMOS: &str = include_str!("fixtures/kosmos310126.xml");
const ROOM: Room = Room::new(12.0, 18.0, 4.2);

fn map() -> StageMap {
    let ao = AdvancedOutput::parse(KOSMOS).unwrap();
    let mut m = StageMap::from_advanced_output(&ao);
    m.room = Some(ROOM);
    m.apply_auto_groups();
    m
}

/// Place the three walls as they hang: left wall on the left side, the centre
/// wall across the stage end, right wall on the right side.
fn placed_map() -> StageMap {
    let mut m = map();
    let id = |m: &StageMap, screen: &str| {
        m.elements
            .iter()
            .find(|e| e.screen_name() == Some(screen))
            .unwrap()
            .id
            .clone()
    };
    let (links, mitte, rechts) = (id(&m, "links"), id(&m, "mitte"), id(&m, "rechts"));
    m.place(
        &links,
        Placement::Surface {
            from: Point2::new(0.0, 6.0),
            to: Point2::new(0.0, 1.0),
            z_bottom: 1.0,
            z_top: 3.4,
        },
    );
    m.place(&mitte, ROOM.surface_on(Wall::Stage, 0.8, 3.8));
    m.place(
        &rechts,
        Placement::Surface {
            from: Point2::new(12.0, 1.0),
            to: Point2::new(12.0, 6.0),
            z_bottom: 1.0,
            z_top: 3.4,
        },
    );
    m
}

#[test]
fn a_room_is_three_measurements_and_four_walls() {
    assert!(ROOM.contains(Vec3::new(6.0, 9.0, 2.0)));
    assert!(!ROOM.contains(Vec3::new(6.0, 9.0, 5.0)));
    assert_eq!(ROOM.center(), Vec3::new(6.0, 9.0, 0.0));

    // Each wall runs left to right as the audience sees it.
    let (a, b) = ROOM.wall(Wall::Stage);
    assert_eq!((a, b), (Point2::new(0.0, 0.0), Point2::new(12.0, 0.0)));
    let (a, b) = ROOM.wall(Wall::Back);
    assert_eq!((a, b), (Point2::new(0.0, 18.0), Point2::new(12.0, 18.0)));
}

#[test]
fn a_slice_gets_a_lower_and_an_upper_edge() {
    let m = placed_map();
    let mitte = m
        .elements
        .iter()
        .find(|e| e.screen_name() == Some("mitte"))
        .unwrap();
    assert_eq!(mitte.placement.surface_height(), Some(3.0));
    // Mid-point sits across the stage wall at half its height.
    assert_eq!(mitte.room_center(), Some(Vec3::new(6.0, 0.0, 2.3)));
    // The canvas region is untouched: it still says which pixels, not where.
    assert_eq!(mitte.bounds.x, 1080.0);
}

#[test]
fn unplaced_elements_are_listed_so_the_ui_can_ask() {
    let m = placed_map();
    // The two feed-only screens were not placed, and they do not hang anywhere.
    let open: Vec<&str> = m
        .unplaced()
        .iter()
        .map(|e| e.screen_name().unwrap())
        .collect();
    assert_eq!(open, vec!["Screen 4", "Screen 5"]);
}

#[test]
fn a_fixture_line_places_and_patches_a_whole_row() {
    // 20 Wild Wash on one bar across the room, 6 channels each, universe 1
    // from address 1.
    let line = FixtureLine::new(
        "Wash",
        Vec3::new(1.0, 4.0, 3.6),
        Vec3::new(11.0, 4.0, 3.6),
        20,
        1,
        1,
        6,
    );
    let pos = line.positions();
    assert_eq!(pos.len(), 20);
    // Evenly spaced, both ends included.
    assert_eq!(pos[0].0, Vec3::new(1.0, 4.0, 3.6));
    assert_eq!(pos[19].0, Vec3::new(11.0, 4.0, 3.6));
    assert!((pos[1].0.x - 1.5263157894736843).abs() < 1e-9);
    // Consecutive addresses in one universe: 1, 7, 13, …
    assert_eq!((pos[0].1, pos[0].2), (1, 1));
    assert_eq!((pos[1].1, pos[1].2), (1, 7));
    assert_eq!((pos[19].1, pos[19].2), (1, 115));
}

#[test]
fn a_line_that_runs_out_of_universe_continues_in_the_next_one() {
    // 6-channel fixtures from address 500: only two fit before 512.
    let line = FixtureLine::new(
        "Par",
        Vec3::new(0.0, 0.0, 3.0),
        Vec3::new(10.0, 0.0, 3.0),
        4,
        2,
        500,
        6,
    );
    let pos = line.positions();
    assert_eq!(
        pos.iter().map(|p| (p.1, p.2)).collect::<Vec<_>>(),
        // 500 and 506 fit (506+5 = 511); 512 would not, so universe 3 starts
        // again at 1. No fixture is split across universes.
        vec![(2, 500), (2, 506), (3, 1), (3, 7)]
    );
}

#[test]
fn a_single_fixture_line_sits_at_its_start_point() {
    let line = FixtureLine::new(
        "Hazer",
        Vec3::new(2.0, 3.0, 0.5),
        Vec3::new(9.0, 3.0, 0.5),
        1,
        1,
        200,
        1,
    );
    let pos = line.positions();
    assert_eq!(pos.len(), 1);
    assert_eq!(pos[0].0, Vec3::new(2.0, 3.0, 0.5));
}

#[test]
fn lamps_and_slices_sweep_together_in_one_group() {
    let mut m = placed_map();
    m.add_fixture_line(&FixtureLine::new(
        "Wash",
        Vec3::new(2.0, 4.0, 3.6),
        Vec3::new(10.0, 4.0, 3.6),
        3,
        1,
        1,
        6,
    ));
    // One group over everything that is placed in the room, left to right.
    let stage = Group::new("Raum", Selector::Any).ordered(GroupOrder::LeftToRight);
    let order: Vec<String> = m
        .members(&stage)
        .iter()
        .filter(|e| e.placement.is_placed())
        .map(|e| e.label.clone())
        .collect();
    assert_eq!(
        order,
        vec![
            "links / Slice 1",  // x 0
            "Wash 1",           // x 2
            "mitte / Slice 1",  // x 6
            "Wash 2",           // x 6 as well, file order decides the tie
            "Wash 3",           // x 10
            "rechts / Slice 1"  // x 12
        ]
    );
}

#[test]
fn front_to_back_orders_by_depth_in_the_room() {
    let mut m = placed_map();
    m.add_fixture_line(&FixtureLine::new(
        "Decke",
        Vec3::new(6.0, 12.0, 4.0),
        Vec3::new(6.0, 16.0, 4.0),
        2,
        1,
        1,
        3,
    ));
    let g = Group::new("Tiefe", Selector::Any).ordered(GroupOrder::FrontToBack);
    let order: Vec<String> = m
        .members(&g)
        .iter()
        .filter(|e| e.placement.is_placed())
        .map(|e| e.label.clone())
        .collect();
    // mitte sits at the stage end (y 0), the side walls at y 3.5, then the
    // ceiling bars at 12 and 16.
    assert_eq!(
        order,
        vec![
            "mitte / Slice 1",
            "links / Slice 1",
            "rechts / Slice 1",
            "Decke 1",
            "Decke 2"
        ]
    );
}

#[test]
fn top_to_bottom_uses_height_once_things_are_placed() {
    let mut m = placed_map();
    m.add_fixture_line(&FixtureLine::new(
        "Boden",
        Vec3::new(3.0, 2.0, 0.3),
        Vec3::new(9.0, 2.0, 0.3),
        1,
        1,
        1,
        3,
    ));
    m.add_fixture_line(&FixtureLine::new(
        "Traverse",
        Vec3::new(3.0, 2.0, 4.0),
        Vec3::new(9.0, 2.0, 4.0),
        1,
        1,
        10,
        3,
    ));
    let g = Group::new("Höhe", Selector::LabelContains { text: "n ".into() })
        .ordered(GroupOrder::TopToBottom);
    let _ = g; // label matching is covered elsewhere; use an explicit group here
    let g = Group::new(
        "Höhe",
        Selector::Ids {
            ids: m
                .elements
                .iter()
                .filter(|e| e.label.starts_with("Boden") || e.label.starts_with("Traverse"))
                .map(|e| e.id.clone())
                .collect(),
        },
    )
    .ordered(GroupOrder::TopToBottom);
    let order: Vec<String> = m.members(&g).iter().map(|e| e.label.clone()).collect();
    assert_eq!(order, vec!["Traverse 1", "Boden 1"]);
}

#[test]
fn around_orders_a_ring_for_the_pillar() {
    // Three projectors around a pillar: a sweep has to walk them in one
    // consistent direction and close without a gap.
    let mut m = map();
    m.add_fixture_line(&FixtureLine::new(
        "P1",
        Vec3::new(6.0, 7.0, 2.0),
        Vec3::new(6.0, 7.0, 2.0),
        1,
        1,
        1,
        3,
    ));
    m.add_fixture_line(&FixtureLine::new(
        "P2",
        Vec3::new(7.7, 10.0, 2.0),
        Vec3::new(7.7, 10.0, 2.0),
        1,
        1,
        4,
        3,
    ));
    m.add_fixture_line(&FixtureLine::new(
        "P3",
        Vec3::new(4.3, 10.0, 2.0),
        Vec3::new(4.3, 10.0, 2.0),
        1,
        1,
        7,
        3,
    ));
    let ring = Group::new(
        "Säule",
        Selector::Ids {
            ids: m
                .elements
                .iter()
                .filter(|e| e.label.starts_with('P'))
                .map(|e| e.id.clone())
                .collect(),
        },
    )
    .ordered(GroupOrder::Around)
    .cyclic();
    assert!(ring.cyclic);
    let order: Vec<String> = m.members(&ring).iter().map(|e| e.label.clone()).collect();
    // Starting towards the stage, then clockwise seen from above.
    assert_eq!(order, vec!["P1 1", "P2 1", "P3 1"]);

    // A sweep over a ring wraps by itself: step 3 is step 0 again.
    let p = Pattern::sweep("ring", &ring, &m, StepUnit::Beat { count: 1.0 });
    assert_eq!(p.len(), 3);
    assert_eq!(p.step_at(3.0, 4.0), Some(0));
}

#[test]
fn a_profile_captures_the_setup_and_owns_the_lamps() {
    let mut m = placed_map();
    m.add_fixture_line(&FixtureLine::new(
        "Wash",
        Vec3::new(2.0, 4.0, 3.6),
        Vec3::new(10.0, 4.0, 3.6),
        4,
        1,
        1,
        6,
    ));
    let profile = StageProfile::capture("Kosmos", &m).for_series("Kosmos");
    assert_eq!(profile.series.as_deref(), Some("Kosmos"));
    assert_eq!(profile.room, Some(ROOM));
    assert_eq!(profile.fixtures.len(), 4);
    // Three placed walls, keyed on their screen because each screen has one slice.
    assert_eq!(profile.placements.len(), 3);
    assert!(profile.placements.iter().all(|p| matches!(
        &p.key,
        ElementKey::Screen { name } if ["links", "mitte", "rechts"].contains(&name.as_str())
    )));
    assert_eq!(profile.groups.len(), m.groups.len());
}

#[test]
fn a_profile_reattaches_after_the_rig_was_rebuilt_with_new_ids() {
    let before = {
        let mut m = placed_map();
        m.add_fixture_line(&FixtureLine::new(
            "Wash",
            Vec3::new(2.0, 4.0, 3.6),
            Vec3::new(10.0, 4.0, 3.6),
            4,
            1,
            1,
            6,
        ));
        m.elements
            .iter_mut()
            .find(|e| e.screen_name() == Some("mitte"))
            .unwrap()
            .latency_ms = 18.0;
        m
    };
    let profile = StageProfile::capture("Kosmos", &before).for_series("Kosmos");
    let json = profile.to_json().unwrap();

    // Next event: same walls, same names, every uniqueId different.
    let rebuilt_xml = KOSMOS
        .replace("17638333", "19000001")
        .replace("17741137", "19000002");
    let ao = AdvancedOutput::parse(&rebuilt_xml).unwrap();
    let mut after = StageMap::from_advanced_output(&ao);
    assert!(after.elements.iter().all(|e| !e.placement.is_placed()));
    assert_ne!(after.elements[0].id, before.elements[0].id);

    let loaded = StageProfile::from_json(&json).unwrap();
    let report = loaded.apply(&mut after);

    assert_eq!(report.placed.len(), 3);
    assert!(report.unmatched.is_empty());
    assert_eq!(report.fixtures_added, 4);
    assert_eq!(after.room, Some(ROOM));
    // The centre wall is back on the stage wall, with its latency.
    let mitte = after
        .elements
        .iter()
        .find(|e| e.screen_name() == Some("mitte"))
        .unwrap();
    assert_eq!(mitte.room_center(), Some(Vec3::new(6.0, 0.0, 2.3)));
    assert_eq!(mitte.latency_ms, 18.0);
    // Groups came along, so a pattern written last time still resolves. The
    // stage group now covers the three walls and the four lamps, because both
    // are elements in the room: that is the point of the shared model.
    assert_eq!(after.members_of("Bühne").len(), 7);
    let walls: Vec<&str> = after
        .members_of("Bühne")
        .iter()
        .filter_map(|e| e.screen_name())
        .collect();
    assert_eq!(walls, vec!["links", "mitte", "rechts"]);
    // The two feed-only screens are still unplaced, and the report says so
    // rather than pretending the stage is complete.
    assert!(!report.is_complete());
    assert_eq!(report.left_unplaced.len(), 2);
}

#[test]
fn a_profile_reports_what_it_could_not_match() {
    let m = placed_map();
    let mut profile = StageProfile::capture("Kosmos", &m);
    profile.placements.push(sc_stage::profile::PlacedElement {
        key: ElementKey::Screen {
            name: "Seitenwand".into(),
        },
        placement: Placement::point(1.0, 1.0, 1.0),
        latency_ms: 0.0,
    });
    let mut other = map();
    let report = profile.apply(&mut other);
    assert_eq!(report.unmatched.len(), 1);
    assert_eq!(
        report.unmatched[0],
        ElementKey::Screen {
            name: "Seitenwand".into()
        }
    );
}

#[test]
fn a_profile_survives_the_round_trip_to_disk() {
    let mut m = placed_map();
    m.add_fixture_line(&FixtureLine::new(
        "Strobe",
        Vec3::new(1.0, 5.0, 3.0),
        Vec3::new(11.0, 5.0, 3.0),
        17,
        1,
        200,
        2,
    ));
    let p = StageProfile::capture("eli", &m).for_series("Kosmos");
    let back = StageProfile::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(p, back);
    assert_eq!(back.fixtures.len(), 17);
}

#[test]
fn loading_a_new_advanced_output_keeps_the_room_and_the_lamps() {
    // What the desktop app does when a different preset is loaded: slices come
    // from the file, but the room was measured once and the lamps hang where
    // they hang, so neither is thrown away.
    let mut before = placed_map();
    before.add_fixture_line(&FixtureLine::new(
        "Wash",
        Vec3::new(2.0, 4.0, 3.6),
        Vec3::new(10.0, 4.0, 3.6),
        4,
        1,
        1,
        6,
    ));

    let ao = AdvancedOutput::parse(KOSMOS).unwrap();
    let mut next = StageMap::from_advanced_output(&ao);
    next.room = before.room;
    for e in before.elements.iter().filter(|e| e.screen_name().is_none()) {
        next.elements.push(e.clone());
    }
    for g in &before.groups {
        if next.group(&g.name).is_none() {
            next.groups.push(g.clone());
        }
    }
    next.apply_auto_groups();

    assert_eq!(next.room, Some(ROOM));
    assert_eq!(
        next.elements
            .iter()
            .filter(|e| e.screen_name().is_none())
            .count(),
        4
    );
    // The slices are fresh from the file, so they are unplaced until a profile
    // is applied: nothing is silently carried over that might have moved.
    assert!(
        next.elements
            .iter()
            .filter(|e| e.screen_name().is_some())
            .all(|e| !e.placement.is_placed())
    );
    // Groups are not duplicated by the auto pass.
    let names: Vec<&str> = next.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, vec!["Bühne", "links", "mitte", "rechts"]);
}
