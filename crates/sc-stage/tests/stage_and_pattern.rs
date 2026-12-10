//! Stage map, groups and patterns, exercised on the real club rig
//! (`kosmos310126.xml`: left / centre / right wall plus a virtual and an NDI
//! screen on a 4080x1080 canvas).

use sc_stage::pattern::{Direction, Pattern, Step, StepUnit, Target};
use sc_stage::stage::{ElementKind, Group, GroupOrder, Selector, StageMap};
use sc_stage::{AdvancedOutput, Rect};

const KOSMOS: &str = include_str!("fixtures/kosmos310126.xml");

fn map() -> StageMap {
    let ao = AdvancedOutput::parse(KOSMOS).unwrap();
    let mut m = StageMap::from_advanced_output(&ao);
    m.apply_auto_groups();
    m
}

#[test]
fn every_slice_becomes_an_addressable_element() {
    let m = map();
    assert_eq!(m.canvas, Some((4080.0, 1080.0)));
    assert_eq!(m.source.as_deref(), Some("kosmos310126"));
    let labels: Vec<&str> = m.elements.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "links / Slice 1",
            "mitte / Slice 1",
            "Screen 4 / Slice 1",
            "rechts / Slice 1",
            "Screen 5 / Slice 1",
        ]
    );
}

#[test]
fn feed_only_screens_are_marked_as_not_in_the_room() {
    let m = map();
    let physical: Vec<&str> = m
        .elements
        .iter()
        .filter(|e| e.is_physical())
        .map(|e| e.screen_name().unwrap())
        .collect();
    // Screen 4 is virtual and Screen 5 is NDI: both feed software, not walls.
    assert_eq!(physical, vec!["links", "mitte", "rechts"]);
    match &m.elements[2].kind {
        ElementKind::VideoSlice { physical, .. } => assert!(!physical),
        other => panic!("expected a slice, got {other:?}"),
    }
}

#[test]
fn auto_groups_make_the_rig_usable_without_a_single_click() {
    let m = map();
    let names: Vec<&str> = m.groups.iter().map(|g| g.name.as_str()).collect();
    // One group for the room, one per physical screen, and canvas thirds for
    // the names the rig does not already use (links/mitte/rechts are taken).
    assert_eq!(names, vec!["Bühne", "links", "mitte", "rechts"]);

    let stage = m.members_of("Bühne");
    assert_eq!(stage.len(), 3);
    // Left to right by canvas position.
    assert_eq!(
        stage
            .iter()
            .map(|e| e.screen_name().unwrap())
            .collect::<Vec<_>>(),
        vec!["links", "mitte", "rechts"]
    );
    assert_eq!(m.members_of("mitte").len(), 1);
}

#[test]
fn a_region_group_survives_renamed_screens() {
    // The point of a region selector: next event the screens may be called
    // something else, the left third of the stage is still the left third.
    let m = map();
    let left_third = Group::new(
        "linke Wand",
        Selector::Region {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 1360.0,
                h: 1080.0,
            },
        },
    );
    let hit: Vec<&str> = m
        .members(&left_third)
        .iter()
        .map(|e| e.screen_name().unwrap())
        .collect();
    // Only the left wall: its centre (x 540) is in that third. "mitte" reaches
    // into it but is centred at 2040, so a region group stays exclusive.
    assert_eq!(hit, vec!["links"]);

    // The greedy variant is there for when touching is what you mean.
    let near = Group::new(
        "alles was reinragt",
        Selector::RegionOverlap {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 1360.0,
                h: 1080.0,
            },
        },
    );
    let touched: Vec<&str> = m
        .members(&near)
        .iter()
        .map(|e| e.screen_name().unwrap())
        .collect();
    assert_eq!(touched, vec!["links", "mitte", "Screen 4", "Screen 5"]);
}

#[test]
fn group_order_decides_the_direction_of_a_sweep() {
    let m = map();
    let rtl = Group::new("Bühne rückwärts", Selector::Physical).ordered(GroupOrder::RightToLeft);
    let order: Vec<&str> = m
        .members(&rtl)
        .iter()
        .map(|e| e.screen_name().unwrap())
        .collect();
    assert_eq!(order, vec!["rechts", "mitte", "links"]);
}

#[test]
fn sweep_generator_builds_one_step_per_place() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    let p = Pattern::sweep("sweep1", &g, &m, StepUnit::Beat { count: 1.0 });
    assert_eq!(p.len(), 3);
    // Step 0 on beat 0, step 1 on beat 1, wrapping after three beats.
    let seen: Vec<&str> = (0..6)
        .map(|b| {
            let step = p.step_at(b as f64, 4.0).unwrap();
            let active = p.resolve(step, &m);
            assert_eq!(active.len(), 1);
            m.element(&active[0].id).unwrap().screen_name().unwrap()
        })
        .collect();
    assert_eq!(
        seen,
        vec!["links", "mitte", "rechts", "links", "mitte", "rechts"]
    );
}

#[test]
fn steps_are_counted_in_musical_time_not_milliseconds() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    // One step per bar: the step only advances every four beats.
    let p = Pattern::sweep("bars", &g, &m, StepUnit::Bar { count: 1.0 });
    assert_eq!(p.step_at(0.0, 4.0), Some(0));
    assert_eq!(p.step_at(3.9, 4.0), Some(0));
    assert_eq!(p.step_at(4.0, 4.0), Some(1));
    assert_eq!(p.step_at(8.0, 4.0), Some(2));
    assert_eq!(p.step_at(12.0, 4.0), Some(0));

    // Sixteenths: four steps per beat.
    let q = Pattern::sweep("16th", &g, &m, StepUnit::Subdivision { per_beat: 4.0 });
    assert_eq!(q.step_at(0.0, 4.0), Some(0));
    assert_eq!(q.step_at(0.25, 4.0), Some(1));
    assert_eq!(q.step_at(0.5, 4.0), Some(2));
    assert_eq!(q.step_at(0.75, 4.0), Some(0));
}

#[test]
fn speed_is_a_live_multiplier_on_the_step_rate() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    let mut p = Pattern::sweep("sweep", &g, &m, StepUnit::Beat { count: 1.0 });
    assert_eq!(p.step_at(1.0, 4.0), Some(1));
    p.speed = 2.0; // twice as fast: step 2 is due where step 1 was
    assert_eq!(p.step_at(1.0, 4.0), Some(2));
    p.speed = 0.5; // half speed: still on step 0 after one beat
    assert_eq!(p.step_at(1.0, 4.0), Some(0));
    assert_eq!(p.step_at(2.0, 4.0), Some(1));
}

#[test]
fn ping_pong_runs_out_and_back_without_repeating_the_ends() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    let p = Pattern::mirror("mirror", &g, &m, StepUnit::Beat { count: 1.0 });
    assert_eq!(p.direction, Direction::PingPong);
    let seq: Vec<usize> = (0..8).map(|b| p.step_at(b as f64, 4.0).unwrap()).collect();
    assert_eq!(seq, vec![0, 1, 2, 1, 0, 1, 2, 1]);
}

#[test]
fn backward_direction_starts_at_the_far_end() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    let mut p = Pattern::sweep("back", &g, &m, StepUnit::Beat { count: 1.0 });
    p.direction = Direction::Backward;
    let seq: Vec<usize> = (0..4).map(|b| p.step_at(b as f64, 4.0).unwrap()).collect();
    assert_eq!(seq, vec![2, 1, 0, 2]);
}

#[test]
fn a_group_target_resolves_against_the_rig_standing_tonight() {
    let m = map();
    let p = Pattern::pulse("pulse", "Bühne", StepUnit::Beat { count: 1.0 });
    // Beat 0: all three walls on. Beat 1: nothing.
    let on = p.active(0.0, 4.0, &m);
    assert_eq!(on.len(), 3);
    assert!(on.iter().all(|a| a.level == 1.0));
    assert!(p.active(1.0, 4.0, &m).is_empty());
}

#[test]
fn element_latency_and_pattern_delay_add_up_to_a_lead_time() {
    let ao = AdvancedOutput::parse(KOSMOS).unwrap();
    let mut m = StageMap::from_advanced_output(&ao);
    m.apply_auto_groups();
    // The centre wall hangs behind an LED processor: 18 ms late.
    let mitte_id = m
        .elements
        .iter()
        .find(|e| e.screen_name() == Some("mitte"))
        .unwrap()
        .id
        .clone();
    m.elements
        .iter_mut()
        .find(|e| e.id == mitte_id)
        .unwrap()
        .latency_ms = 18.0;

    let mut p = Pattern::pulse("pulse", "Bühne", StepUnit::Beat { count: 1.0 });
    p.delay_ms = 5.0;
    let on = p.active(0.0, 4.0, &m);
    let lead = |screen: &str| {
        on.iter()
            .find(|a| m.element(&a.id).unwrap().screen_name() == Some(screen))
            .unwrap()
            .lead_ms
    };
    // A positive pattern delay fires late (negative lead); a slow signal chain
    // fires early. mitte: 18 ms earlier for its projector, 5 ms later for the
    // pattern delay.
    assert_eq!(lead("links"), -5.0);
    assert_eq!(lead("mitte"), 13.0);
    assert_eq!(lead("rechts"), -5.0);
}

#[test]
fn a_disabled_element_drops_out_of_every_group() {
    let ao = AdvancedOutput::parse(KOSMOS).unwrap();
    let mut m = StageMap::from_advanced_output(&ao);
    m.apply_auto_groups();
    assert_eq!(m.members_of("Bühne").len(), 3);
    let id = m.elements[0].id.clone();
    m.elements.iter_mut().find(|e| e.id == id).unwrap().enabled = false;
    assert_eq!(m.members_of("Bühne").len(), 2);
}

#[test]
fn one_element_hit_twice_in_a_step_is_sent_once_at_the_louder_level() {
    let m = map();
    let links = m
        .elements
        .iter()
        .find(|e| e.screen_name() == Some("links"))
        .unwrap()
        .id
        .clone();
    let mut p = Pattern::new("mixed", "Group plus element", StepUnit::Beat { count: 1.0 });
    p.steps = vec![Step {
        targets: vec![
            Target::Group {
                name: "Bühne".into(),
            },
            Target::Element { id: links.clone() },
        ],
        level: 0.4,
    }];
    let on = p.active(0.0, 4.0, &m);
    assert_eq!(on.len(), 3);
    assert_eq!(on.iter().filter(|a| a.id == links).count(), 1);
}

#[test]
fn alternate_splits_the_stage_in_two_phases() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    let p = Pattern::alternate("alt", &g, &m, StepUnit::Beat { count: 1.0 });
    assert_eq!(p.len(), 2);
    let first: Vec<&str> = p
        .resolve(0, &m)
        .iter()
        .map(|a| m.element(&a.id).unwrap().screen_name().unwrap())
        .collect();
    let second: Vec<&str> = p
        .resolve(1, &m)
        .iter()
        .map(|a| m.element(&a.id).unwrap().screen_name().unwrap())
        .collect();
    assert_eq!(first, vec!["links", "rechts"]);
    assert_eq!(second, vec!["mitte"]);
}

#[test]
fn patterns_and_groups_survive_json_for_config_and_ui() {
    let m = map();
    let g = m.group("Bühne").unwrap().clone();
    let p = Pattern::sweep("sweep1", &g, &m, StepUnit::Bar { count: 1.0 });
    let json = serde_json::to_string(&p).unwrap();
    let back: Pattern = serde_json::from_str(&json).unwrap();
    assert_eq!(p, back);

    let gjson = serde_json::to_string(&m.groups).unwrap();
    let gback: Vec<Group> = serde_json::from_str(&gjson).unwrap();
    assert_eq!(m.groups, gback);
}
