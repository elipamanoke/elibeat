use super::*;
use sc_events::ArgValue;

const MS: MonoNs = 1_000_000;

/// Clock at `bpm`, 4/4, beat 0 at t = 0, described at time `t`.
fn snap(bpm: f64, t: MonoNs) -> ClockSnapshot {
    let mut s = ClockSnapshot::idle(t);
    let b = t as f64 / (60e9 / bpm);
    s.bpm = bpm;
    s.beat_position = b;
    s.beat_number = b.floor() as i64;
    s.beats_per_bar = 4;
    s.beat_in_bar = (s.beat_number.rem_euclid(4)) as u8;
    s.bar_number = s.beat_number.div_euclid(4);
    s.beat_phase = b.fract();
    s.confidence = 1.0;
    s.status = sc_types::SyncStatus::Locked;
    s
}

fn osc(addr: &str) -> Action {
    Action::Osc {
        output: "osc".into(),
        address: addr.into(),
        args: vec![ArgValue::Velocity],
    }
}

fn pattern(id: &str, len: u16, reps: u16, lane: &str, steps: &[f32]) -> Pattern {
    Pattern {
        id: id.into(),
        name: id.into(),
        length: len,
        repeats: reps,
        steps: [(lane.to_string(), steps.to_vec())].into_iter().collect(),
    }
}

fn seq(patterns: Vec<Pattern>, chain: ChainMode) -> Sequencer {
    Sequencer {
        id: "s".into(),
        name: "Seq".into(),
        enabled: true,
        steps_per_beat: 4,
        chain,
        auto_start: false,
        lanes: vec![Lane {
            id: "a".into(),
            name: "A".into(),
            mute: false,
            actions: vec![osc("/a")],
            envelope: None,
        }],
        patterns,
    }
}

/// Run the engine from `t0` to `t1` in 5 ms ticks at a constant tempo.
fn run(e: &mut SeqEngine, bpm: f64, t0: MonoNs, t1: MonoNs) -> (Vec<Scheduled>, Vec<SeqFired>) {
    let mut out = Vec::new();
    let mut fired = Vec::new();
    let mut t = t0;
    while t <= t1 {
        e.tick(&snap(bpm, t), t, &mut out, &mut fired);
        t += 5 * MS;
    }
    (out, fired)
}

#[test]
fn chain_positions_follow_repeats() {
    let s = seq(
        vec![
            pattern("p1", 4, 2, "a", &[1.0]),
            pattern("p2", 2, 3, "a", &[1.0]),
        ],
        ChainMode::Loop,
    );
    // p1: rel 0..8 (2 passes of 4), p2: rel 8..14 (3 passes of 2), loop 14.
    assert_eq!(
        s.position(5),
        Some(Position {
            pattern: 0,
            pass: 1,
            step: 1
        })
    );
    assert_eq!(
        s.position(11),
        Some(Position {
            pattern: 1,
            pass: 1,
            step: 1
        })
    );
    assert_eq!(s.position(14).unwrap().pattern, 0);
    let mut stop = s.clone();
    stop.chain = ChainMode::Stop;
    assert_eq!(stop.position(14), None);
    let mut hold = s.clone();
    hold.chain = ChainMode::HoldLast;
    assert_eq!(
        hold.position(17),
        Some(Position {
            pattern: 1,
            pass: 4,
            step: 1
        })
    );
}

#[test]
fn steps_fire_on_the_grid_and_chain_advances() {
    // 120 BPM, 4 steps per beat → a step every 125 ms.
    let s = seq(
        vec![
            pattern("p1", 4, 2, "a", &[1.0, 0.0, 0.5, 0.0]),
            pattern("p2", 4, 1, "a", &[0.0, 1.0, 0.0, 1.0]),
        ],
        ChainMode::Loop,
    );
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    let s0 = snap(120.0, 100 * MS);
    assert!(e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Bar
        },
        &s0,
        100 * MS
    ));
    // Bar 2 starts at beat 4 = 2 s; run 3 bars.
    let (out, fired) = run(&mut e, 120.0, 100 * MS, 8000 * MS);
    let first = &fired[0];
    assert_eq!(first.due_ns, 2000 * MS);
    assert_eq!(first.position.pattern, 0);
    // Every step is fired exactly once and lands on the 125 ms grid.
    for w in fired.windows(2) {
        assert_eq!(w[1].step_index, w[0].step_index + 1);
        assert_eq!(w[1].due_ns - w[0].due_ns, 125 * MS);
    }
    // Steps 8..12 play p2, then the chain loops to p1.
    assert_eq!(fired[8].position.pattern, 1);
    assert_eq!(fired[12].position.pattern, 0);
    // Messages: p1 has 2 hits per pass ×2, p2 has 2 → 6 per 12-step chain.
    let hits: Vec<_> = out
        .iter()
        .filter(|m| m.due_ns < 2000 * MS + 12 * 125 * MS)
        .collect();
    assert_eq!(hits.len(), 6);
    assert_eq!(hits[1].due_ns, 2250 * MS);
    match &hits[1].msg {
        OutMsg::Osc { args, .. } => assert_eq!(args, &vec![OscArg::Float(0.5)]),
        m => panic!("{m:?}"),
    }
    // Nothing is due before it was scheduled minus the look-ahead.
    assert!(out.iter().all(|m| m.due_ns >= 2000 * MS));
}

#[test]
fn stop_mode_ends_the_chain() {
    let s = seq(vec![pattern("p1", 4, 1, "a", &[1.0; 4])], ChainMode::Stop);
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Step,
        },
        &snap(120.0, 0),
        0,
    );
    let (out, fired) = run(&mut e, 120.0, 0, 3000 * MS);
    assert_eq!(fired.len(), 4);
    assert_eq!(out.len(), 4);
    assert!(!e.status(&snap(120.0, 3000 * MS), 3000 * MS)[0].running);
}

#[test]
fn jump_waits_for_the_end_of_the_pattern_pass() {
    let s = seq(
        vec![
            pattern("p1", 8, 4, "a", &[1.0]),
            pattern("p2", 8, 4, "a", &[1.0]),
        ],
        ChainMode::Loop,
    );
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Step,
        },
        &snap(120.0, 0),
        0,
    );
    let (_, f1) = run(&mut e, 120.0, 0, 300 * MS);
    let t = 305 * MS;
    assert!(e.command(
        &SeqCommand::Jump {
            id: "s".into(),
            pattern: 1,
            launch: Launch::PatternEnd
        },
        &snap(120.0, t),
        t
    ));
    assert_eq!(e.status(&snap(120.0, t), t)[0].queued, Some(1));
    let (_, f2) = run(&mut e, 120.0, t, 2000 * MS);
    let all: Vec<_> = f1.iter().chain(&f2).collect();
    // Steps 0..8 are p1's first pass, then p2 starts at step 8 (1 s).
    assert!(all[..8].iter().all(|f| f.position.pattern == 0));
    assert_eq!(all[8].position.pattern, 1);
    assert_eq!(all[8].position.step, 0);
    assert_eq!(all[8].due_ns, 1000 * MS);
}

#[test]
fn envelope_renders_attack_hold_release_and_rests() {
    let mut s = seq(
        vec![pattern("p1", 4, 1, "a", &[1.0, 0.0, 0.0, 0.0])],
        ChainMode::Stop,
    );
    s.lanes[0].actions.clear();
    s.lanes[0].envelope = Some(Envelope {
        output: "osc".into(),
        target: EnvTarget::Osc {
            address: "/dim".into(),
        },
        min: 0.0,
        max: 1.0,
        attack: 100.0,
        hold: 50.0,
        release: 200.0,
        unit: TimeUnit::Ms,
        curve: Curve::Linear,
        rate_hz: 100.0,
        velocity: true,
    });
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Step,
        },
        &snap(120.0, MS),
        MS,
    );
    let (out, _) = run(&mut e, 120.0, MS, 1500 * MS);
    let vals: Vec<(MonoNs, f32)> = out
        .iter()
        .map(|m| match &m.msg {
            OutMsg::Osc { args, .. } => match args[0] {
                OscArg::Float(f) => (m.due_ns, f),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        })
        .collect();
    // Step 1 is at 125 ms; first value is 0 at that time, ramps up 10 ms apart.
    assert_eq!(vals[0], (125 * MS, 0.0));
    assert!((vals[5].1 - 0.5).abs() < 1e-3, "{:?}", vals[5]);
    // Peak reached, held (no duplicates while held), then falls.
    let peak = vals.iter().position(|v| (v.1 - 1.0).abs() < 1e-6).unwrap();
    assert_eq!(vals[peak].0, 225 * MS);
    assert!(vals[peak + 1].0 >= 275 * MS);
    // Ends exactly on the resting value at 125 + 350 ms, sent once.
    let last = *vals.last().unwrap();
    assert_eq!(last, (475 * MS, 0.0));
    assert!(vals.windows(2).all(|w| w[1].0 > w[0].0), "monotonic times");
}

#[test]
fn envelope_retriggers_and_scales_by_velocity() {
    let mut s = seq(vec![pattern("p1", 2, 1, "a", &[1.0, 0.5])], ChainMode::Stop);
    s.lanes[0].actions.clear();
    s.lanes[0].envelope = Some(Envelope {
        output: "dmx".into(),
        target: EnvTarget::Dmx { channel: 5 },
        min: 0.0,
        max: 1.0,
        attack: 0.0,
        hold: 0.0,
        release: 1.0, // one beat = 500 ms at 120 BPM
        unit: TimeUnit::Beats,
        curve: Curve::Exponential,
        rate_hz: 50.0,
        velocity: true,
    });
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Step,
        },
        &snap(120.0, MS),
        MS,
    );
    let (out, _) = run(&mut e, 120.0, MS, 2000 * MS);
    let v: Vec<(MonoNs, u8)> = out
        .iter()
        .map(|m| match &m.msg {
            OutMsg::Dmx { channel, values } => {
                assert_eq!(*channel, 5);
                (m.due_ns, values[0])
            }
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(v[0], (125 * MS, 255));
    // Second step at 250 ms restarts at half level.
    let re = v.iter().find(|x| x.0 == 250 * MS).unwrap();
    assert_eq!(re.1, 128);
    // Ends at 250 + 500 ms on 0.
    assert_eq!(*v.last().unwrap(), (750 * MS, 0));
}

#[test]
fn midi_note_velocity_is_scaled_and_auto_start_waits_for_the_bar() {
    let mut s = seq(vec![pattern("p1", 4, 1, "a", &[0.5])], ChainMode::Loop);
    s.auto_start = true;
    s.lanes[0].actions = vec![Action::MidiNote {
        output: "midi".into(),
        channel: 1,
        note: 36,
        velocity: 100,
        length_ms: 20.0,
    }];
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    let (out, _) = run(&mut e, 120.0, 300 * MS, 2100 * MS);
    let on = out
        .iter()
        .find(|m| matches!(m.msg, OutMsg::Midi(MidiMsg::NoteOn { .. })))
        .unwrap();
    assert_eq!(on.due_ns, 2000 * MS);
    assert_eq!(
        on.msg,
        OutMsg::Midi(MidiMsg::NoteOn {
            ch: 1,
            note: 36,
            vel: 50
        })
    );
}

#[test]
fn set_keeps_running_sequencers_and_validates() {
    let s = seq(vec![pattern("p1", 4, 1, "a", &[1.0])], ChainMode::Loop);
    let mut e = SeqEngine::new(vec![s.clone()], 50 * MS);
    e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Step,
        },
        &snap(120.0, 0),
        0,
    );
    run(&mut e, 120.0, 0, 600 * MS);
    let mut s2 = s.clone();
    s2.patterns[0].steps.insert("a".into(), vec![0.0, 1.0]);
    e.set(vec![s2]);
    let (_, fired) = run(&mut e, 120.0, 605 * MS, 1000 * MS);
    assert!(!fired.is_empty());
    // Steps up to 650 ms (look-ahead) were already scheduled: 6 is next.
    assert_eq!(fired[0].step_index, 6);

    let mut bad = s.clone();
    bad.patterns[0].repeats = 0;
    assert!(validate_all(&[bad]).is_err());
    assert!(validate_all(&[s.clone(), s]).is_err());
}

#[test]
fn json_roundtrip_with_defaults() {
    let j = r#"{"id":"x","name":"X","lanes":[{"id":"l","name":"L",
        "envelope":{"output":"o","target":{"type":"osc","address":"/v"},"attack":0.25,"release":1}}],
        "patterns":[{"id":"p","name":"A","steps":{"l":[1,0,0.5]}}]}"#;
    let s: Sequencer = serde_json::from_str(j).unwrap();
    assert_eq!(s.steps_per_beat, 4);
    assert_eq!(s.patterns[0].length, 16);
    assert_eq!(s.patterns[0].repeats, 1);
    let env = s.lanes[0].envelope.as_ref().unwrap();
    assert_eq!(env.rate_hz, 60.0);
    assert_eq!(env.unit, TimeUnit::Beats);
    assert!(s.validate().is_ok());
    let back: Sequencer = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(back, s);
}

#[test]
fn each_lane_sends_its_own_osc_address() {
    // Two lanes on the same steps, each with its own Resolume address: both
    // addresses go out, each from its own lane, none copied to the other.
    let mut s = seq(
        vec![pattern("p1", 4, 1, "a", &[1.0, 1.0, 1.0, 1.0])],
        ChainMode::Loop,
    );
    s.lanes[0].actions = vec![osc("/composition/layers/1/clips/2/connect")];
    s.lanes.push(Lane {
        id: "b".into(),
        name: "B".into(),
        mute: false,
        actions: vec![osc("/composition/layers/2/clips/3/connect")],
        envelope: None,
    });
    s.patterns[0]
        .steps
        .insert("b".into(), vec![1.0, 0.0, 1.0, 0.0]);
    let mut e = SeqEngine::new(vec![s], 50 * MS);
    let s0 = snap(120.0, 100 * MS);
    assert!(e.command(
        &SeqCommand::Start {
            id: "s".into(),
            launch: Launch::Bar
        },
        &s0,
        100 * MS
    ));
    let (out, _) = run(&mut e, 120.0, 100 * MS, 2000 * MS + 4 * 125 * MS - MS);
    let sent: Vec<(String, String)> = out
        .iter()
        .filter(|m| m.due_ns < 2000 * MS + 4 * 125 * MS)
        .map(|m| match &m.msg {
            OutMsg::Osc { address, .. } => (m.rule_id.clone(), address.clone()),
            m => panic!("{m:?}"),
        })
        .collect();
    let of = |lane: &str| -> Vec<&str> {
        sent.iter()
            .filter(|(r, _)| r.ends_with(&format!(":{lane}")))
            .map(|(_, a)| a.as_str())
            .collect()
    };
    assert_eq!(of("a"), vec!["/composition/layers/1/clips/2/connect"; 4]);
    assert_eq!(of("b"), vec!["/composition/layers/2/clips/3/connect"; 2]);
}
