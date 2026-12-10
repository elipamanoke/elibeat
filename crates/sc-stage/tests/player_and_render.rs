//! Playing a show against the clock and rendering it for lamps and slices.
//!
//! The stage is `kosmos_lumiverse_4.xml`: the club preset with four 16-pixel
//! RGB bars on channels 1, 49, 97 and 145. The last two were added by
//! `add_to_lumiverse`, and that exact file was imported into Arena 7.29.0 on
//! 2026-12-10 without error, so the rig under these tests is one Arena loads.

use sc_stage::stage::{ElementKind, Group, GroupOrder, Selector};
use sc_stage::{
    AdvancedOutput, Cue, CueEvent, CueList, Density, Go, Look, LookLayer, Pattern, Player, Rgb,
    SliceOsc, StageMap, StageShow, Step, StepUnit, Target, render_dmx, render_slices,
};

const FOUR: &str = include_str!("fixtures/kosmos_lumiverse_4.xml");

fn stage() -> StageMap {
    let mut m = StageMap::from_advanced_output(&AdvancedOutput::parse(FOUR).unwrap());
    let lamps: Vec<String> = lamp_ids(&m);
    m.groups.push(Group {
        name: "Lampen".into(),
        selector: Selector::Ids { ids: lamps },
        order: GroupOrder::FileOrder,
        cyclic: false,
    });
    m
}

fn lamp_ids(m: &StageMap) -> Vec<String> {
    m.elements
        .iter()
        .filter(|e| matches!(e.kind, ElementKind::Fixture { .. }))
        .map(|e| e.id.clone())
        .collect()
}

fn lamp(m: &StageMap, n: usize) -> String {
    lamp_ids(m)[n].clone()
}

/// Sweep over the four bars, one per beat; pulse on all of them.
fn show(m: &StageMap) -> StageShow {
    let g = m.group("Lampen").unwrap().clone();
    let sweep = Pattern::sweep("sweep", &g, m, StepUnit::Beat { count: 1.0 });
    let pulse = Pattern::pulse("pulse", "Lampen", StepUnit::Beat { count: 1.0 });
    let look = |id: &str, pat: &str, colour: Rgb| Look {
        id: id.into(),
        name: id.into(),
        layers: vec![LookLayer {
            colour,
            ..LookLayer::new(pat)
        }],
    };
    let cue = |id: &str, look: &str, go: Go| Cue {
        id: id.into(),
        name: id.into(),
        look: look.into(),
        go,
    };
    StageShow {
        patterns: vec![sweep, pulse],
        looks: vec![
            look("lauf", "sweep", Rgb(255, 0, 0)),
            look("puls", "pulse", Rgb(0, 0, 255)),
        ],
        cue_list: CueList {
            cues: vec![cue("A", "lauf", Go::NextBar), cue("B", "puls", Go::Now)],
            ..Default::default()
        },
    }
}

#[test]
fn the_stage_has_the_four_bars_arena_accepted() {
    let m = stage();
    let addr: Vec<u16> = m
        .elements
        .iter()
        .filter_map(|e| match e.kind {
            ElementKind::Fixture { address, .. } => Some(address),
            _ => None,
        })
        .collect();
    assert_eq!(addr, vec![1, 49, 97, 145]);
}

#[test]
fn go_lands_on_the_grid_it_names() {
    assert_eq!(Go::Now.at(5.3, 4.0), 5.3);
    assert_eq!(Go::NextBeat.at(5.3, 4.0), 6.0);
    assert_eq!(Go::NextBar.at(5.3, 4.0), 8.0);
    // A press a hair before the bar takes that bar, not the one after.
    assert_eq!(Go::NextBar.at(7.9999999, 4.0), 8.0);
    assert_eq!(Go::NextBar.at(8.0, 4.0), 8.0);
    assert_eq!(Go::NextPhrase { bars: 8 }.at(13.0, 4.0), 32.0);
    assert_eq!(Go::NextPhrase { bars: 8 }.at(33.0, 4.0), 64.0);
}

#[test]
fn a_cue_waits_for_its_bar_and_then_takes_over() {
    let m = stage();
    let mut p = Player::new(show(&m));
    assert!(p.go("A", 5.3, 4.0));
    p.advance(7.5, 4.0);
    assert_eq!(p.current(), None, "not before the bar");
    assert!(p.frame(7.5, 4.0, 128.0, 1.0, &m).cells.is_empty());
    p.advance(8.0, 4.0);
    assert_eq!(p.current(), Some("A"));
    // Beat 8 is step 0 of the sweep: first bar on, the rest off.
    let f = p.frame(8.2, 4.0, 128.0, 1.0, &m);
    assert_eq!(f.level(&lamp(&m, 0)), 1.0);
    assert_eq!(f.level(&lamp(&m, 1)), 0.0);
    let f = p.frame(9.2, 4.0, 128.0, 1.0, &m);
    assert_eq!(f.level(&lamp(&m, 1)), 1.0);
    assert_eq!(f.level(&lamp(&m, 0)), 0.0);
}

#[test]
fn the_last_press_wins() {
    let m = stage();
    let mut p = Player::new(show(&m));
    p.go("A", 1.0, 4.0);
    p.go("B", 2.0, 4.0);
    p.advance(2.0, 4.0);
    assert_eq!(p.current(), Some("B"));
}

#[test]
fn a_drop_calls_the_cue_bound_to_it() {
    let m = stage();
    let mut s = show(&m);
    s.cue_list.on_event.insert(CueEvent::Drop, "B".into());
    let mut p = Player::new(s);
    assert!(
        !p.event(CueEvent::Break, 10.0, 4.0),
        "nothing bound to a break"
    );
    assert!(p.event(CueEvent::Drop, 10.0, 4.0));
    p.advance(10.0, 4.0);
    assert_eq!(p.current(), Some("B"));
}

#[test]
fn the_list_steps_on_by_itself_at_every_phrase() {
    let m = stage();
    let mut s = show(&m);
    s.cue_list.advance_every_bars = Some(8);
    let mut p = Player::new(s);
    let mut seen = Vec::new();
    // Three and a half phrases of 8 bars, polled four times per beat.
    let mut b = 0.0;
    while b < 112.0 {
        p.advance(b, 4.0);
        let c = p.current().map(str::to_string);
        if seen.last() != Some(&c) {
            seen.push(c);
        }
        b += 0.25;
    }
    assert_eq!(
        seen,
        vec![None, Some("A".into()), Some("B".into()), Some("A".into())],
        "first phrase dark, then A, B, A at beats 32, 64, 96"
    );
}

#[test]
fn an_explicit_call_is_not_overruled_by_the_phrase() {
    let m = stage();
    let mut s = show(&m);
    s.cue_list.advance_every_bars = Some(8);
    s.cue_list.cues[0].go = Go::NextPhrase { bars: 8 };
    let mut p = Player::new(s);
    p.advance(0.0, 4.0);
    p.go("B", 30.0, 4.0); // B is Go::Now
    p.advance(30.0, 4.0);
    assert_eq!(p.current(), Some("B"));
}

#[test]
fn a_slow_output_sees_the_next_step_early_and_a_delay_makes_it_late() {
    let mut m = stage();
    let l1 = lamp(&m, 1);
    // 20 ms of signal chain on the second bar. At 120 BPM a beat is 500 ms,
    // so it must switch 0.04 beats before the grid.
    m.elements
        .iter_mut()
        .find(|e| e.id == l1)
        .unwrap()
        .latency_ms = 20.0;
    let mut p = Player::new(show(&m));
    p.go("A", 0.0, 4.0);
    p.advance(0.0, 4.0);
    // Step 1 (bar two) starts at beat 1.0.
    assert_eq!(p.frame(0.95, 4.0, 120.0, 1.0, &m).level(&l1), 0.0);
    assert_eq!(p.frame(0.97, 4.0, 120.0, 1.0, &m).level(&l1), 1.0);
    // The others keep the grid.
    assert_eq!(p.frame(0.97, 4.0, 120.0, 1.0, &m).level(&lamp(&m, 0)), 1.0);

    // A 50 ms pattern delay at 120 BPM is 0.1 beats late for everyone.
    m.elements
        .iter_mut()
        .find(|e| e.id == l1)
        .unwrap()
        .latency_ms = 0.0;
    let mut s = show(&m);
    s.patterns[0].delay_ms = 50.0;
    let mut p = Player::new(s);
    p.go("A", 0.0, 4.0);
    p.advance(0.0, 4.0);
    assert_eq!(p.frame(1.05, 4.0, 120.0, 1.0, &m).level(&l1), 0.0);
    assert_eq!(p.frame(1.15, 4.0, 120.0, 1.0, &m).level(&l1), 1.0);
}

#[test]
fn energy_fills_and_thins_a_pattern_without_flicker() {
    let m = stage();
    let mut s = show(&m);
    s.looks[1].layers[0].density = Some(Density {
        at_low: 0.25,
        at_high: 1.0,
    });
    let mut p = Player::new(s);
    p.go("B", 0.0, 4.0);
    p.advance(0.0, 4.0);
    let lit = |beats: f64, energy: f32| {
        let f = p.frame(beats, 4.0, 128.0, energy, &m);
        (0..4)
            .filter(|&i| f.level(&lamp(&m, i)) > 0.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(lit(0.1, 0.0), vec![0], "quiet: one bar of four");
    assert_eq!(lit(0.1, 1.0), vec![0, 1, 2, 3], "full: all four");
    assert_eq!(lit(0.1, 0.5).len(), 3, "half way: ceil(4 x 0.625)");
    // Two of four are spread across the rig, not bunched at one end.
    assert_eq!(
        lit(0.1, 0.3),
        vec![0, 2],
        "ceil(4 x 0.475) = 2, evenly spread"
    );
    // Same energy, later in the same step: the same bars, no flicker.
    assert_eq!(lit(0.1, 0.5), lit(0.9, 0.5));
    // The off step of the pulse stays off whatever the energy.
    assert!(lit(1.1, 1.0).is_empty());
}

#[test]
fn one_frame_becomes_dmx_for_every_bar_on_its_own_address() {
    let m = stage();
    let mut p = Player::new(show(&m));
    p.go("A", 0.0, 4.0);
    p.advance(0.0, 4.0);
    let mut f = p.frame(0.5, 4.0, 128.0, 1.0, &m);
    // Half level, to see the scaling.
    for c in f.cells.values_mut() {
        c.level = 0.5;
    }
    let dmx = render_dmx(&f, &m);
    assert!(dmx.skipped.is_empty());
    assert_eq!(dmx.writes.len(), 4, "every bar is written, lit or not");
    let starts: Vec<u16> = dmx.writes.iter().map(|w| w.channel).collect();
    assert_eq!(starts, vec![1, 49, 97, 145]);
    // Bar one: 16 pixels of red at half level.
    let first = &dmx.writes[0].values;
    assert_eq!(first.len(), 48);
    assert!(first.chunks(3).all(|px| px == [128, 0, 0]));
    // The others are dark, so the last step really turns off.
    assert!(
        dmx.writes[1..]
            .iter()
            .all(|w| w.values.iter().all(|&v| v == 0))
    );
}

#[test]
fn a_colour_format_it_does_not_know_is_skipped_not_guessed() {
    let mut m = stage();
    if let ElementKind::Fixture { color_format, .. } = &mut m
        .elements
        .iter_mut()
        .find(|e| matches!(e.kind, ElementKind::Fixture { .. }))
        .unwrap()
        .kind
    {
        *color_format = Some("cmy-zoom".into());
    }
    let dmx = render_dmx(&Default::default(), &m);
    assert_eq!(dmx.writes.len(), 3);
    assert!(matches!(
        &dmx.skipped[..],
        [sc_stage::DmxSkip::UnknownFormat { format, .. }] if format == "cmy-zoom"
    ));
}

#[test]
fn the_same_frame_gives_one_osc_value_per_video_slice() {
    let m = stage();
    let slices: Vec<String> = m
        .elements
        .iter()
        .filter(|e| matches!(e.kind, ElementKind::VideoSlice { .. }))
        .map(|e| e.id.clone())
        .collect();
    let mut s = show(&m);
    s.patterns.push(Pattern {
        steps: vec![Step::on(vec![Target::Element {
            id: slices[0].clone(),
        }])],
        ..Pattern::new("v", "v", StepUnit::Beat { count: 1.0 })
    });
    s.looks[0].layers.push(LookLayer::new("v"));
    let mut p = Player::new(s);
    p.go("A", 0.0, 4.0);
    p.advance(0.0, 4.0);
    let f = p.frame(0.5, 4.0, 128.0, 1.0, &m);
    let all = render_slices(
        &f,
        &m,
        &SliceOsc {
            address: "/eli/{index}/{screen}".into(),
            physical_only: false,
        },
    );
    assert_eq!(all.len(), slices.len());
    assert_eq!(all[0].1, 1.0, "the slice in the look is lit");
    assert!(all[1..].iter().all(|(_, v)| *v == 0.0));
    assert_eq!(all[0].0, "/eli/1/links");
    // Screen names with spaces are made OSC-safe.
    assert!(all.iter().any(|(a, _)| a == "/eli/3/Screen_4"));
}

#[test]
fn a_show_survives_json() {
    let m = stage();
    let mut s = show(&m);
    s.cue_list.on_event.insert(CueEvent::Drop, "B".into());
    s.cue_list.advance_every_bars = Some(16);
    s.looks[0].layers[0].density = Some(Density {
        at_low: 0.5,
        at_high: 1.0,
    });
    let back: StageShow = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(back, s);
}

/// A density rule thins its own layer. It must not take back an element that
/// an earlier layer lit at the same level.
#[test]
fn a_thinned_layer_leaves_an_equal_layer_underneath_alone() {
    let m = stage();
    let mut s = show(&m);
    s.looks.push(Look {
        id: "zwei".into(),
        name: "zwei".into(),
        layers: vec![
            LookLayer {
                colour: Rgb(255, 0, 0),
                ..LookLayer::new("pulse")
            },
            LookLayer {
                colour: Rgb(0, 0, 255),
                density: Some(Density {
                    at_low: 0.25,
                    at_high: 0.25,
                }),
                ..LookLayer::new("pulse")
            },
        ],
    });
    s.cue_list.cues.push(Cue {
        id: "Z".into(),
        name: "Z".into(),
        look: "zwei".into(),
        go: Go::Now,
    });
    let mut p = Player::new(s);
    assert!(p.go("Z", 0.0, 4.0));
    p.advance(0.0, 4.0);
    let f = p.frame(0.1, 4.0, 128.0, 0.0, &m);
    for n in 0..4 {
        assert_eq!(
            f.level(&lamp(&m, n)),
            1.0,
            "bar {n}: the red layer has no density and lights every bar"
        );
    }
}

/// A clock stopped and started again by a tapped or typed tempo begins at
/// beat 0. A cue waiting for the next bar takes the next bar of the new
/// count, not the bar it was waiting for in the old one.
#[test]
fn a_waiting_cue_takes_the_next_bar_after_the_clock_restarts() {
    let m = stage();
    let mut p = Player::new(show(&m));
    p.advance(600.5, 4.0);
    assert!(p.go("A", 600.5, 4.0));
    // Restart at beat 0 before beat 604 came.
    let mut b = 0.0;
    while b < 8.0 && p.current().is_none() {
        p.advance(b, 4.0);
        b += 0.25;
    }
    assert_eq!(
        p.current(),
        Some("A"),
        "landed within two bars of the restart"
    );
}

/// After such a restart the list goes on stepping at every phrase of the new
/// count instead of waiting for the phrase it had reached before.
#[test]
fn the_list_keeps_stepping_after_the_clock_restarts() {
    let m = stage();
    let mut s = show(&m);
    s.cue_list.advance_every_bars = Some(8);
    let mut p = Player::new(s);
    let mut b = 0.0;
    while b < 600.0 {
        p.advance(b, 4.0);
        b += 0.25;
    }
    let before = p.current().map(str::to_string);
    let mut seen = vec![before.clone()];
    let mut b = 0.0;
    while b < 72.0 {
        p.advance(b, 4.0);
        let c = p.current().map(str::to_string);
        if seen.last() != Some(&c) {
            seen.push(c);
        }
        b += 0.25;
    }
    assert_eq!(
        seen.len(),
        3,
        "two steps, at beats 32 and 64 of the new count: {seen:?}"
    );
}

/// `{index}` is the slice's position among all video slices in file order,
/// as documented on `SliceOsc`, also when some are left out: a slice keeps
/// its address when another one is switched off or is not physical.
#[test]
fn a_slice_keeps_its_index_when_others_are_left_out() {
    let mut m = stage();
    let slices: Vec<usize> = m
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.kind, ElementKind::VideoSlice { .. }))
        .map(|(i, _)| i)
        .collect();
    assert!(slices.len() >= 3);
    m.elements[slices[0]].enabled = false;
    if let ElementKind::VideoSlice { physical, .. } = &mut m.elements[slices[1]].kind {
        *physical = false;
    }
    for i in &slices[2..] {
        if let ElementKind::VideoSlice { physical, .. } = &mut m.elements[*i].kind {
            *physical = true;
        }
    }
    let out = render_slices(
        &sc_stage::Frame::default(),
        &m,
        &SliceOsc {
            address: "/eli/{index}".into(),
            physical_only: true,
        },
    );
    let want: Vec<String> = (3..=slices.len()).map(|n| format!("/eli/{n}")).collect();
    assert_eq!(out.into_iter().map(|o| o.0).collect::<Vec<_>>(), want);
}
