use super::*;
use sc_events::ArgValue;
use sc_output::{OscArg, OutMsg};
use sc_track::{BeatGrid, GridBeat, Phrase, TrackMeta};

fn track(title: &str) -> Arc<TrackData> {
    Arc::new(TrackData {
        meta: TrackMeta {
            title: title.into(),
            artist: "Artist".into(),
            duration_s: 300,
            tempo: 128.0,
            ..Default::default()
        },
        grid: Some(BeatGrid::new(
            (0..640)
                .map(|i| GridBeat {
                    beat_in_bar: (i % 4 + 1) as u8,
                    tempo_x100: 12800,
                    time_ms: (i as f64 * 468.75) as u32,
                })
                .collect(),
        )),
        phrases: vec![
            Phrase {
                start_beat: 1,
                end_beat: 33,
                kind: "intro".into(),
                fill_start_beat: None,
            },
            Phrase {
                start_beat: 33,
                end_beat: 97,
                kind: "up".into(),
                fill_start_beat: Some(93),
            },
            Phrase {
                start_beat: 97,
                end_beat: 161,
                kind: "chorus".into(),
                fill_start_beat: None,
            },
        ],
        ..Default::default()
    })
}

fn osc(addr: &str) -> Action {
    Action::Osc {
        output: "o".into(),
        address: addr.into(),
        args: vec![
            ArgValue::PlayerNumber,
            ArgValue::TrackTitle,
            ArgValue::PhraseKind,
            ArgValue::TrackBeat,
        ],
    }
}

fn show(sig: &str) -> Show {
    Show {
        cues: vec![ShowCue {
            id: "c1".into(),
            name: "Drop".into(),
            enabled: true,
            track: sig.into(),
            start_beat: 10,
            end_beat: 14,
            filter: PlayerFilter::Any,
            entered: vec![osc("/entered")],
            started: vec![osc("/started")],
            beat: vec![osc("/beat")],
            ended: vec![osc("/ended")],
            exited: vec![osc("/exited")],
        }],
        phrase_triggers: vec![PhraseTrigger {
            id: "p1".into(),
            name: "Phr".into(),
            enabled: true,
            kinds: vec!["up".into(), "chorus".into()],
            filter: PlayerFilter::OnAir,
            track: TrackMatch::Any,
            started: vec![osc("/ph/start")],
            beat: vec![],
            fill: vec![osc("/ph/fill")],
            ended: vec![osc("/ph/end")],
        }],
        track_triggers: vec![TrackTrigger {
            id: "t1".into(),
            name: "Track".into(),
            enabled: true,
            filter: PlayerFilter::Any,
            track: TrackMatch::TitleContains("nacht".into()),
            loaded: vec![osc("/t/loaded")],
            started: vec![osc("/t/started")],
            stopped: vec![osc("/t/stopped")],
            unloaded: vec![osc("/t/unloaded")],
        }],
    }
}

struct H {
    e: ShowEngine,
    out: Vec<Scheduled>,
    snap: ClockSnapshot,
    t: MonoNs,
}

impl H {
    fn step(&mut self, p: &PlayerInput) -> Vec<String> {
        self.t += 1_000_000;
        self.out.clear();
        self.e.update(p, &self.snap, self.t, &mut self.out);
        self.out
            .iter()
            .map(|s| match &s.msg {
                OutMsg::Osc { address, .. } => address.clone(),
                _ => String::new(),
            })
            .collect()
    }
}

fn input(t: &Arc<TrackData>, beat: u32, playing: bool) -> PlayerInput {
    PlayerInput {
        player: 2,
        track: Some(t.clone()),
        beat: Some(beat),
        beat_at_ns: None,
        playing,
        on_air: true,
        master: true,
        bpm: 128.0,
    }
}

fn harness(sig: &str) -> H {
    H {
        e: ShowEngine::new(show(sig)),
        out: Vec::new(),
        snap: ClockSnapshot::idle(0),
        t: 0,
    }
}

#[test]
fn cue_lifecycle_while_playing() {
    let t = track("Nachtfahrt");
    let mut h = harness(&t.meta.signature());
    assert_eq!(h.step(&input(&t, 8, true)), ["/t/loaded", "/t/started"]);
    assert!(h.step(&input(&t, 9, true)).is_empty());
    assert_eq!(
        h.step(&input(&t, 10, true)),
        ["/entered", "/started", "/beat"]
    );
    assert_eq!(h.step(&input(&t, 11, true)), ["/beat"]);
    // same beat again (status packet): nothing
    assert!(h.step(&input(&t, 11, true)).is_empty());
    assert_eq!(h.step(&input(&t, 12, true)), ["/beat"]);
    assert_eq!(h.step(&input(&t, 13, true)), ["/beat"]);
    assert_eq!(h.step(&input(&t, 14, true)), ["/ended", "/exited"]);
}

#[test]
fn cueing_while_paused_and_stop_inside() {
    let t = track("Nachtfahrt");
    let mut h = harness(&t.meta.signature());
    h.step(&input(&t, 1, false));
    assert_eq!(h.step(&input(&t, 11, false)), ["/entered"]);
    assert_eq!(h.step(&input(&t, 11, true)), ["/started", "/t/started"]);
    assert_eq!(h.step(&input(&t, 12, false)), ["/ended", "/t/stopped"]);
    // jump out (hot cue) while paused
    assert_eq!(h.step(&input(&t, 200, false)), ["/exited"]);
}

#[test]
fn jumps_do_not_fire_beats() {
    let t = track("Nachtfahrt");
    let mut h = harness(&t.meta.signature());
    h.step(&input(&t, 10, true));
    // loop back inside the cue: no "/beat" for a backwards jump
    assert!(h.step(&input(&t, 10, true)).is_empty());
    assert!(h.step(&input(&t, 13, true)).is_empty(), "jump of 3 beats");
}

#[test]
fn other_track_does_not_match() {
    let t = track("Nachtfahrt");
    let other = track("Something else");
    let mut h = harness(&t.meta.signature());
    assert!(h.step(&input(&other, 10, true)).is_empty());
    // swap to the right track mid-way
    assert_eq!(
        h.step(&input(&t, 11, true)),
        ["/entered", "/started", "/beat", "/t/loaded", "/t/started"]
    );
    // unload
    let mut gone = input(&t, 11, false);
    gone.track = None;
    gone.beat = None;
    assert_eq!(
        h.step(&gone),
        ["/ended", "/exited", "/t/stopped", "/t/unloaded"]
    );
}

#[test]
fn phrases_with_filter_and_fill() {
    let t = track("Phrasey");
    let mut h = harness("none");
    assert!(
        h.step(&input(&t, 31, true)).is_empty(),
        "intro not selected"
    );
    h.step(&input(&t, 32, true));
    let fired = h.step(&input(&t, 33, true));
    assert_eq!(fired, ["/ph/start"]);
    // phrase kind and title templated
    match &h.out[0].msg {
        OutMsg::Osc { args, .. } => {
            assert_eq!(args[0], OscArg::Int(2));
            assert_eq!(args[1], OscArg::Str("Phrasey".into()));
            assert_eq!(args[2], OscArg::Str("up".into()));
            assert_eq!(args[3], OscArg::Int(33));
        }
        m => panic!("{m:?}"),
    }
    for b in 34..93 {
        assert!(h.step(&input(&t, b, true)).is_empty(), "beat {b}");
    }
    assert_eq!(h.step(&input(&t, 93, true)), ["/ph/fill"]);
    for b in 94..97 {
        h.step(&input(&t, b, true));
    }
    assert_eq!(h.step(&input(&t, 97, true)), ["/ph/end", "/ph/start"]);
    // off air: phrase trigger ends, no new starts
    let mut off = input(&t, 98, true);
    off.on_air = false;
    assert_eq!(h.step(&off), ["/ph/end"], "filter ends the trigger");
    assert!(
        h.step(&input(&t, 98, false)).is_empty(),
        "stop: nothing active"
    );
    assert_eq!(
        h.step(&input(&t, 98, true)),
        ["/ph/start"],
        "resume inside phrase"
    );
}

#[test]
fn fired_log_and_timestamps() {
    let t = track("Nachtfahrt");
    let mut h = harness(&t.meta.signature());
    let mut p = input(&t, 10, true);
    h.t = 5_000_000_000;
    p.beat_at_ns = Some(4_999_500_000);
    h.step(&p);
    assert!(h.out.iter().all(|s| s.due_ns == 4_999_500_000));
    let mut log = Vec::new();
    h.e.drain_fired(&mut log);
    assert!(
        log.iter()
            .any(|f| f.id == "c1" && f.event == "entered" && f.beat == 10)
    );
}

#[test]
fn serde_and_validation() {
    let s = show("sig");
    let j = serde_json::to_string(&s).unwrap();
    let back: Show = serde_json::from_str(&j).unwrap();
    assert_eq!(back, s);
    assert!(s.validate().is_ok());
    let mut bad = s.clone();
    bad.cues[0].end_beat = 10;
    assert!(bad.validate().is_err());
    let mut dup = s;
    dup.track_triggers[0].id = "c1".into();
    assert!(dup.validate().is_err());
    assert_eq!(dup.outputs().into_iter().collect::<Vec<_>>(), ["o"]);
}
