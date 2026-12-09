use sc_events::*;
use sc_output::{MidiMsg, OutMsg};
use sc_types::{ClockSnapshot, MonoNs, MusicalEvent, SyncStatus};

const T0: MonoNs = 1_000_000_000;

/// Ideal clock: beat 0 (= bar 0 downbeat) at T0, constant tempo, optional beat shift.
fn snap(now: MonoNs, bpm: f64, shift_beats: f64) -> ClockSnapshot {
    let pos = (now - T0) as f64 * bpm / 60e9 + shift_beats;
    let bn = pos.floor() as i64;
    let mut s = ClockSnapshot::idle(now);
    s.bpm = bpm;
    s.beat_position = pos;
    s.beat_number = bn;
    s.beat_in_bar = bn.rem_euclid(4) as u8;
    s.bar_number = bn.div_euclid(4);
    s.beat_phase = pos.rem_euclid(1.0);
    s.status = SyncStatus::Locked;
    s.confidence = 0.9;
    s
}

fn osc_rule(id: &str, c: Condition) -> TriggerRule {
    TriggerRule {
        id: id.into(),
        name: id.into(),
        enabled: true,
        condition: c,
        actions: vec![Action::Osc {
            output: "o".into(),
            address: format!("/{id}"),
            args: vec![ArgValue::BeatInBar],
        }],
        priority: 0,
        exclusive_group: None,
        quantize: Quantize::Off,
        grace_ms: 0.0,
        offset_ms: 0.0,
        cooldown_ms: 0.0,
    }
}

fn run(
    rules: Vec<TriggerRule>,
    secs: f64,
    bpm: f64,
    shift: impl Fn(MonoNs) -> f64,
) -> Vec<Scheduled> {
    let mut e = TriggerEngine::new(TriggerEngineConfig::default(), rules);
    let mut out = Vec::new();
    let mut t = T0 - 100_000_000;
    while t < T0 + (secs * 1e9) as MonoNs {
        e.tick(&snap(t, bpm, shift(t)), &[], t, &mut out);
        t += 7_000_000; // deliberately not a divisor of the beat period
    }
    out
}

#[test]
fn downbeats_fire_once_per_bar_at_exact_times() {
    let out = run(
        vec![osc_rule("db", Condition::Downbeat)],
        8.0,
        120.0,
        |_| 0.0,
    );
    // 120 BPM, 4/4 → bar = 2 s; bars at 0, 2, 4, 6 s and (lookahead) maybe 8 s.
    let times: Vec<MonoNs> = out.iter().map(|s| s.due_ns - T0).collect();
    assert!(times.len() >= 4, "{times:?}");
    for (i, t) in times.iter().enumerate() {
        assert!(
            (t - i as i64 * 2_000_000_000).abs() < 1_000,
            "bar {i} at {t}"
        );
    }
    for s in &out {
        let OutMsg::Osc { args, .. } = &s.msg else {
            panic!()
        };
        assert_eq!(args[0], sc_output::OscArg::Int(1));
    }
}

#[test]
fn subdivisions_and_lead_offset() {
    let mut r = osc_rule("16th", Condition::Subdivision { per_beat: 4 });
    r.offset_ms = -10.0;
    let out = run(vec![r], 4.0, 128.0, |_| 0.0);
    let period = 60e9 / 128.0 / 4.0;
    let mut prev = None;
    for (i, s) in out.iter().enumerate() {
        let ideal = T0 + (i as f64 * period) as MonoNs - 10_000_000;
        assert!(
            (s.due_ns - ideal).abs() < 1_000,
            "#{i}: {} vs {}",
            s.due_ns,
            ideal
        );
        if let Some(p) = prev {
            assert!(s.due_ns > p);
        }
        prev = Some(s.due_ns);
    }
    assert!(out.len() >= 4 * 128 * 4 / 60 - 1);
}

#[test]
fn backward_snap_does_not_double_fire() {
    // At 1.3 s the clock is corrected 0.2 beat backwards.
    let shift = |t: MonoNs| if t > T0 + 1_300_000_000 { -0.2 } else { 0.0 };
    let out = run(
        vec![osc_rule("b", Condition::EveryNBeats { n: 1, offset: 0 })],
        3.0,
        120.0,
        shift,
    );
    let mut keys: Vec<i64> = out
        .iter()
        .map(|s| ((s.due_ns - T0) as f64 / 5e8).round() as i64)
        .collect();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n, "duplicate beats fired");
}

#[test]
fn forward_snap_skips_but_keeps_grid() {
    // Forward correction of 0.3 beat must not fire the skipped beat twice nor fire off-grid.
    let shift = |t: MonoNs| if t > T0 + 1_100_000_000 { 0.3 } else { 0.0 };
    let out = run(
        vec![osc_rule("b", Condition::EveryNBeats { n: 1, offset: 0 })],
        3.0,
        120.0,
        shift,
    );
    for s in &out {
        let beats = (s.due_ns - T0) as f64 / 5e8;
        let frac = (beats + 0.3).rem_euclid(1.0);
        assert!(
            beats < 2.3 || !(1e-3..=1.0 - 1e-3).contains(&frac),
            "off grid at {beats}"
        );
    }
}

#[test]
fn beat_in_bar_and_every_n_bars() {
    let out = run(
        vec![
            osc_rule("b3", Condition::BeatInBar { beat: 3 }),
            osc_rule("2bars", Condition::EveryNBars { n: 2, offset: 0 }),
        ],
        8.0,
        120.0,
        |_| 0.0,
    );
    let b3: Vec<f64> = out
        .iter()
        .filter(|s| s.rule_id == "b3")
        .map(|s| (s.due_ns - T0) as f64 / 5e8)
        .collect();
    assert!(
        b3.iter().all(|b| (b.round() as i64).rem_euclid(4) == 2),
        "{b3:?}"
    );
    let bars: Vec<f64> = out
        .iter()
        .filter(|s| s.rule_id == "2bars")
        .map(|s| (s.due_ns - T0) as f64 / 2e9)
        .collect();
    assert!(
        bars.iter().all(|b| (b.round() as i64).rem_euclid(2) == 0),
        "{bars:?}"
    );
}

#[test]
fn exclusive_group_priority() {
    let mut hi = osc_rule("hi", Condition::Downbeat);
    hi.priority = 10;
    hi.exclusive_group = Some("g".into());
    let mut lo = osc_rule("lo", Condition::EveryNBeats { n: 1, offset: 0 });
    lo.exclusive_group = Some("g".into());
    let out = run(vec![lo, hi], 4.0, 120.0, |_| 0.0);
    for s in &out {
        let beat = ((s.due_ns - T0) as f64 / 5e8).round() as i64;
        let expected = if beat % 4 == 0 { "hi" } else { "lo" };
        assert_eq!(s.rule_id, expected, "beat {beat}");
    }
}

#[test]
fn drop_quantized_to_next_bar_with_grace() {
    let mut r = osc_rule("drop", Condition::Drop);
    r.quantize = Quantize::Bar;
    r.grace_ms = 80.0;
    let mut e = TriggerEngine::new(TriggerEngineConfig::default(), vec![r.clone()]);
    let mut out = Vec::new();
    // Detected 1.1 s into bar 1 (bar 1 = 2…4 s) → next bar at 4 s.
    let now = T0 + 3_100_000_000;
    e.tick(&snap(now, 120.0, 0.0), &[MusicalEvent::Drop], now, &mut out);
    assert_eq!(out.len(), 1);
    assert!((out[0].due_ns - (T0 + 4_000_000_000)).abs() < 1_000);
    // Detected 50 ms after a downbeat (within grace) → snaps to that downbeat, i.e. "now".
    let mut e = TriggerEngine::new(TriggerEngineConfig::default(), vec![r]);
    out.clear();
    let now = T0 + 4_050_000_000;
    e.tick(&snap(now, 120.0, 0.0), &[MusicalEvent::Drop], now, &mut out);
    assert_eq!(out[0].due_ns, now);
}

#[test]
fn bpm_threshold_hysteresis_and_cooldown() {
    let mut r = osc_rule(
        "fast",
        Condition::BpmAbove {
            bpm: 130.0,
            hysteresis: 1.0,
        },
    );
    r.cooldown_ms = 0.0;
    let mut e = TriggerEngine::new(TriggerEngineConfig::default(), vec![r]);
    let mut out = Vec::new();
    let seq = [128.0, 130.5, 131.5, 130.2, 131.8, 128.5, 131.2];
    for (i, bpm) in seq.iter().enumerate() {
        let t = T0 + i as i64 * 100_000_000;
        e.tick(&snap(t, *bpm, 0.0), &[], t, &mut out);
    }
    // Fires on 131.5 (crossing +hyst) and again on 131.2 after dropping below 129.
    assert_eq!(out.len(), 2);
}

#[test]
fn midi_note_has_note_off_and_player_filter() {
    let r = TriggerRule {
        actions: vec![Action::MidiNote {
            output: "m".into(),
            channel: 1,
            note: 36,
            velocity: 100,
            length_ms: 30.0,
        }],
        ..osc_rule("p2", Condition::PlayerStarted { player: Some(2) })
    };
    let mut e = TriggerEngine::new(TriggerEngineConfig::default(), vec![r]);
    let mut out = Vec::new();
    e.tick(
        &snap(T0, 120.0, 0.0),
        &[
            MusicalEvent::PlayerStarted { player: 1 },
            MusicalEvent::PlayerStarted { player: 2 },
        ],
        T0,
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[0].msg,
        OutMsg::Midi(MidiMsg::NoteOn {
            ch: 1,
            note: 36,
            vel: 100
        })
    );
    assert_eq!(out[1].due_ns - out[0].due_ns, 30_000_000);
    assert_eq!(e.log.total, 1);
}

#[test]
fn midi_clock_24ppqn_start_and_stop() {
    let mut g = MidiClockGen::new("m");
    let mut out = Vec::new();
    let mut t = T0 - 50_000_000;
    while t < T0 + 2_000_000_000 {
        g.tick(&snap(t, 120.0, 0.0), t, &mut out);
        t += 3_000_000;
    }
    let s = snap(t, 120.0, 0.0);
    let mut stopped = s;
    stopped.status = SyncStatus::Stopped;
    g.tick(&stopped, t, &mut out);
    let clocks: Vec<MonoNs> = out
        .iter()
        .filter(|s| s.msg == OutMsg::Midi(MidiMsg::Clock))
        .map(|s| s.due_ns)
        .collect();
    // First pulse on beat 0 (start of bar → MIDI Start, SPP 0).
    assert_eq!(
        out[0].msg,
        OutMsg::Midi(MidiMsg::SongPosition { sixteenths: 0 })
    );
    assert_eq!(out[1].msg, OutMsg::Midi(MidiMsg::Start));
    assert!((clocks[0] - T0).abs() < 1_000);
    let period = 60e9 / 120.0 / 24.0;
    for w in clocks.windows(2) {
        assert!(((w[1] - w[0]) as f64 - period).abs() < 1_000.0);
    }
    assert!(clocks.len() >= 4 * 24, "{}", clocks.len());
    assert_eq!(out.last().unwrap().msg, OutMsg::Midi(MidiMsg::Stop));
}

#[test]
fn midi_clock_mid_bar_start_uses_continue_and_spp() {
    let mut g = MidiClockGen::new("m");
    let mut out = Vec::new();
    let t = T0 + 2_600_000_000; // bar 1, beat 1.2
    g.tick(&snap(t, 120.0, 0.0), t, &mut out);
    let MidiMsg::SongPosition { sixteenths } = (match &out[0].msg {
        OutMsg::Midi(m) => m.clone(),
        _ => panic!(),
    }) else {
        panic!()
    };
    // Next sixteenth after beat 5.2 is beat 5.25 → 21 sixteenths from song start (bar 0).
    // SPP is relative to the current bar start in this implementation: 5.25 − 4 = 1.25 beats = 5.
    assert_eq!(sixteenths, 5);
    assert_eq!(out[1].msg, OutMsg::Midi(MidiMsg::Continue));
}

#[test]
fn rules_json_roundtrip() {
    let mut r = osc_rule("x", Condition::EveryNBars { n: 4, offset: 0 });
    r.actions.push(Action::Dmx {
        output: "dmx".into(),
        channel: 10,
        value: ArgValue::Int(255),
        release_ms: Some(100.0),
        release_value: 0,
    });
    let j = serde_json::to_string_pretty(&vec![r.clone()]).unwrap();
    let back: Vec<TriggerRule> = serde_json::from_str(&j).unwrap();
    assert_eq!(back[0], r);
    let minimal: TriggerRule = serde_json::from_str(r#"{"id":"a","name":"A","condition":{"type":"downbeat"},"actions":[{"type":"osc","output":"res","address":"/go"}]}"#).unwrap();
    assert!(minimal.enabled);
}
