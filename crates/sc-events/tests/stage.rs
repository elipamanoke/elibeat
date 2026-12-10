//! The stage show on a simulated clock, on the club's four bars.

use sc_events::{EnergyFollower, Scheduled, StageGenerator, StageOutputs};
use sc_output::{OscArg, OutMsg};
use sc_stage::stage::{ElementKind, Group, GroupOrder, Selector};
use sc_stage::{
    AdvancedOutput, Cue, CueEvent, CueList, Go, Look, LookLayer, Pattern, Rgb, SliceOsc, StageMap,
    StageShow, StepUnit,
};
use sc_types::{ClockSnapshot, MonoNs, MusicalEvent, OnsetKind, SyncStatus};

const FOUR: &str = include_str!("../../sc-stage/tests/fixtures/kosmos_lumiverse_4.xml");
const BPM: f64 = 120.0;
/// One beat at 120 BPM.
const BEAT: MonoNs = 500_000_000;

fn clock(at: MonoNs, status: SyncStatus) -> ClockSnapshot {
    let mut s = ClockSnapshot::idle(0);
    s.at_ns = 0;
    s.bpm = BPM;
    s.status = status;
    let _ = at;
    s
}

fn stage() -> StageMap {
    let mut m = StageMap::from_advanced_output(&AdvancedOutput::parse(FOUR).unwrap());
    let ids = m
        .elements
        .iter()
        .filter(|e| matches!(e.kind, ElementKind::Fixture { .. }))
        .map(|e| e.id.clone())
        .collect();
    m.groups.push(Group {
        name: "Lampen".into(),
        selector: Selector::Ids { ids },
        order: GroupOrder::FileOrder,
        cyclic: false,
    });
    m
}

fn universe(m: &StageMap) -> u16 {
    m.elements
        .iter()
        .find_map(|e| match e.kind {
            ElementKind::Fixture { universe, .. } => Some(universe),
            _ => None,
        })
        .unwrap()
}

fn generator() -> StageGenerator {
    let m = stage();
    let g = m.group("Lampen").unwrap().clone();
    let show = StageShow {
        patterns: vec![
            Pattern::sweep("sweep", &g, &m, StepUnit::Beat { count: 1.0 }),
            Pattern::pulse("pulse", "Lampen", StepUnit::Beat { count: 1.0 }),
        ],
        looks: vec![Look {
            id: "drop".into(),
            name: "Drop".into(),
            layers: vec![LookLayer {
                colour: Rgb(255, 0, 0),
                ..LookLayer::new("pulse")
            }],
        }],
        cue_list: CueList {
            cues: vec![Cue {
                id: "D".into(),
                name: "Drop".into(),
                look: "drop".into(),
                go: Go::NextBeat,
            }],
            on_event: [(CueEvent::Drop, "D".to_string())].into(),
            advance_every_bars: None,
        },
    };
    let u = universe(&m);
    StageGenerator::new(
        m,
        show,
        StageOutputs {
            dmx: [(u, "artnet".to_string())].into(),
            // The laptop export has only virtual and NDI screens, so send all
            // slices, not only physical ones.
            slices: Some((
                "resolume".into(),
                SliceOsc {
                    physical_only: false,
                    ..Default::default()
                },
            )),
            latency_ms: 0.0,
        },
    )
}

/// The runs of every DMX message, flattened, plus how many messages there were.
fn dmx(out: &[Scheduled]) -> Vec<(u16, Vec<u8>)> {
    out.iter()
        .flat_map(|s| match &s.msg {
            OutMsg::DmxRuns { runs } => runs
                .iter()
                .map(|r| (r.channel, r.values.clone()))
                .collect::<Vec<_>>(),
            OutMsg::Dmx { .. } => panic!("stage frames must leave as one DmxRuns message"),
            _ => Vec::new(),
        })
        .collect()
}

fn dmx_messages(out: &[Scheduled]) -> usize {
    out.iter()
        .filter(|s| matches!(s.msg, OutMsg::Dmx { .. } | OutMsg::DmxRuns { .. }))
        .count()
}

#[test]
fn a_groove_with_a_kick_on_every_beat_runs_hot() {
    let mut e = EnergyFollower::default();
    let mut b: f64 = 0.0;
    while b < 16.0 {
        if b.fract() == 0.0 {
            e.on_event(
                &MusicalEvent::Onset {
                    kind: OnsetKind::Kick,
                    strength: 1.0,
                },
                b,
            );
        }
        e.update(b);
        b += 0.25;
    }
    assert!(
        e.value() > 0.95,
        "groove plus four kicks a bar: {}",
        e.value()
    );
}

#[test]
fn a_break_falls_slowly_and_silence_goes_dark() {
    let mut e = EnergyFollower::default();
    for i in 0..16 {
        e.on_event(
            &MusicalEvent::Onset {
                kind: OnsetKind::Kick,
                strength: 1.0,
            },
            i as f64,
        );
        e.update(i as f64);
    }
    let hot = e.value();
    e.on_event(&MusicalEvent::BreakStart, 16.0);
    // One beat into the break the kicks are still in the window and the value
    // falls with the 4-beat release, not at once.
    let after_one = e.update(17.0);
    assert!(after_one > 0.75 && after_one < hot, "{after_one}");
    let mut v = 0.0;
    for i in 18..48 {
        v = e.update(i as f64);
    }
    assert!(
        (v - 0.3).abs() < 0.02,
        "a kickless break settles at 0.3: {v}"
    );
    e.on_event(&MusicalEvent::SilenceStart, 48.0);
    for i in 49..90 {
        v = e.update(i as f64);
    }
    assert!(v < 0.01, "silence: {v}");
    // A drop brings it back up within a beat or two.
    e.on_event(&MusicalEvent::Drop, 90.0);
    let up = e.update(92.0);
    assert!(up > 0.6, "attack is fast: {up}");
}

#[test]
fn a_drop_calls_its_cue_on_the_next_beat_and_lights_every_bar() {
    let mut g = generator();
    let s = clock(0, SyncStatus::Locked);
    let mut out = Vec::new();
    // Beat 2.3: the drop arrives.
    let t = (2.3 * BEAT as f64) as MonoNs;
    g.tick(&s, &[MusicalEvent::Drop], t, &mut out);
    assert!(
        dmx(&out).iter().all(|(_, v)| v.iter().all(|&x| x == 0)),
        "nothing before the next beat"
    );
    // Beat 3.1 is step 1 of the pulse (off); beat 4.1 is step 0 again (on).
    out.clear();
    g.tick(&s, &[], 4 * BEAT + BEAT / 10, &mut out);
    let d = dmx(&out);
    assert_eq!(
        dmx_messages(&out),
        1,
        "all four bars in one message, one packet"
    );
    assert_eq!(
        d.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![1, 49, 97, 145]
    );
    for (_, v) in &d {
        assert_eq!(v.len(), 48);
        assert!(v.chunks(3).all(|px| px == [255, 0, 0]), "red, full");
    }
    assert_eq!(g.player.current(), Some("D"));
}

#[test]
fn a_stopped_clock_holds_the_last_frame_instead_of_blacking_out() {
    let mut g = generator();
    let mut out = Vec::new();
    let run = clock(0, SyncStatus::Locked);
    g.tick(&run, &[MusicalEvent::Drop], 0, &mut out);
    g.tick(&run, &[], 4 * BEAT + BEAT / 10, &mut out);
    let lit = g.last_frame.clone();
    assert!(!lit.cells.is_empty());
    // The deck stops; time goes on for two seconds.
    let stop = clock(0, SyncStatus::Stopped);
    for i in 1..=4 {
        out.clear();
        g.tick(&stop, &[], 4 * BEAT + BEAT / 10 + i * BEAT, &mut out);
        assert_eq!(g.last_frame, lit, "held at tick {i}");
    }
}

#[test]
fn slices_are_sent_on_change_and_refreshed_once_a_second() {
    let mut g = generator();
    let s = clock(0, SyncStatus::Locked);
    let osc = |out: &[Scheduled]| {
        out.iter()
            .filter(|x| matches!(x.msg, OutMsg::Osc { .. }))
            .count()
    };
    let mut out = Vec::new();
    g.tick(&s, &[], 0, &mut out);
    let first = osc(&out);
    assert!(first > 0, "the first tick sends every slice");
    out.clear();
    g.tick(&s, &[], 50_000_000, &mut out);
    assert_eq!(osc(&out), 0, "nothing changed, nothing sent");
    out.clear();
    g.tick(&s, &[], 1_050_000_000, &mut out);
    assert_eq!(osc(&out), first, "full refresh after a second");
    assert!(out.iter().all(|x| match &x.msg {
        OutMsg::Osc { args, .. } => matches!(args[..], [OscArg::Float(_)]),
        _ => true,
    }));
}

#[test]
fn the_energy_fader_overrides_the_analyser() {
    let mut g = generator();
    g.energy_override = Some(0.0);
    let mut s = g.player.show.clone();
    s.looks[0].layers[0].density = Some(sc_stage::Density {
        at_low: 0.25,
        at_high: 1.0,
    });
    g.player = sc_stage::Player::new(s);
    let c = clock(0, SyncStatus::Locked);
    let mut out = Vec::new();
    g.tick(&c, &[MusicalEvent::Drop], 0, &mut out);
    out.clear();
    g.tick(&c, &[], 2 * BEAT + BEAT / 10, &mut out);
    let lit = dmx(&out)
        .iter()
        .filter(|(_, v)| v.iter().any(|&x| x > 0))
        .count();
    assert_eq!(lit, 1, "fader at zero: one bar of four");
}

/// The clock's downbeat is not always at a multiple of four beats: DJ Link and
/// "align downbeat" move only the bar offset. A cue on the next bar must land
/// on the bar the clock reports, not on `beat_position / 4`.
#[test]
fn a_next_bar_cue_lands_on_the_clocks_downbeat_not_on_a_multiple_of_four() {
    let mut g = generator();
    let mut show = g.player.show.clone();
    show.cue_list.cues[0].go = Go::NextBar;
    g.player = sc_stage::Player::new(show);
    // Beat 1.5, and the clock says beat 1 starts a bar: bars begin at 1, 5, 9.
    let mut s = clock(0, SyncStatus::Locked);
    s.beat_position = 1.5;
    s.beat_number = 1;
    s.beat_in_bar = 0;
    s.bar_number = 0;
    let at = |beat: f64| ((beat - 1.5) * BEAT as f64) as MonoNs;
    let mut out = Vec::new();
    g.tick(&s, &[], at(1.5), &mut out);
    assert!(g.go("D", &s, at(1.5)));
    g.tick(&s, &[], at(4.1), &mut out);
    assert_eq!(
        g.player.current(),
        None,
        "beat 4.1 is the last beat of the bar that started at 1"
    );
    g.tick(&s, &[], at(5.1), &mut out);
    assert_eq!(g.player.current(), Some("D"), "the bar starts at beat 5");
}

/// With 100 ms to compensate, a tick 50 ms before beat 4 already carries the
/// frame of beat 4 and is due when beat 4 is 50 ms old: the output sends it
/// 100 ms early, so the lamps change on the beat.
#[test]
fn frames_are_computed_and_due_one_output_latency_ahead() {
    let mut g = generator();
    g.outputs.latency_ms = 100.0;
    let s = clock(0, SyncStatus::Locked);
    let mut out = Vec::new();
    g.tick(&s, &[MusicalEvent::Drop], 0, &mut out);
    // The drop cue lands on beat 1; the pulse is on at even beats.
    out.clear();
    let now = 4 * BEAT - 50_000_000;
    g.tick(&s, &[], now, &mut out);
    assert!(!out.is_empty());
    assert!(out.iter().all(|m| m.due_ns == now + 100_000_000));
    let d = dmx(&out);
    assert!(
        !d.is_empty() && d.iter().all(|(_, v)| v.iter().any(|&x| x > 0)),
        "beat 4 is on: the frame is the one for 50 ms after the beat"
    );
}

/// A clock stopped and started again by a tapped or typed tempo begins at
/// beat 0 (`MasterClock::start`). The energy must follow the music after
/// that, not freeze until the old position comes round again.
#[test]
fn energy_follows_the_music_after_the_clock_restarts_at_beat_zero() {
    let mut e = EnergyFollower::default();
    for i in 0..=600 {
        e.on_event(
            &MusicalEvent::Onset {
                kind: OnsetKind::Kick,
                strength: 1.0,
            },
            i as f64,
        );
        e.update(i as f64);
    }
    assert!(e.value() > 0.95);
    // Restart at beat 0 into a break without kicks.
    e.on_event(&MusicalEvent::BreakStart, 0.0);
    let mut v = 0.0;
    for i in 0..32 {
        v = e.update(i as f64);
    }
    assert!(
        (v - 0.3).abs() < 0.02,
        "a kickless break after the restart settles at 0.3: {v}"
    );
}
