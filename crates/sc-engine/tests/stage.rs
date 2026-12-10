//! End-to-end: synthetic audio → clock → stage show → Art-Net over UDP.
//!
//! The rig is the club's four LED bars from `kosmos_lumiverse_4.xml`, the file
//! Arena 7.29 imported on 2026-12-10. A pulse cue lights all four on every
//! other beat; what is checked is what arrives on the wire: real ArtDmx
//! packets, the bars on their own addresses, on and off with the music.

use sc_engine::{AudioSource, Command, Engine, EngineConfig, StageSettings};
use sc_output::{OutputConfig, OutputKind};
use sc_stage::stage::{ElementKind, Group, GroupOrder, Selector};
use sc_stage::{
    AdvancedOutput, Cue, CueList, Go, Look, LookLayer, Pattern, Rgb, StageMap, StageShow, StepUnit,
};
use sc_types::SourceKind;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

const FOUR: &str = include_str!("../../sc-stage/tests/fixtures/kosmos_lumiverse_4.xml");

fn stage() -> (StageMap, u16) {
    let mut m = StageMap::from_advanced_output(&AdvancedOutput::parse(FOUR).unwrap());
    let fixtures: Vec<_> = m
        .elements
        .iter()
        .filter_map(|e| match e.kind {
            ElementKind::Fixture { universe, .. } => Some((e.id.clone(), universe)),
            _ => None,
        })
        .collect();
    let universe = fixtures[0].1;
    m.groups.push(Group {
        name: "Lampen".into(),
        selector: Selector::Ids {
            ids: fixtures.into_iter().map(|f| f.0).collect(),
        },
        order: GroupOrder::FileOrder,
        cyclic: false,
    });
    (m, universe)
}

#[test]
fn a_pulse_cue_reaches_the_bars_as_art_net_on_the_beat() {
    // Art-Net has a fixed port. Bound before the engine starts, so nothing
    // sent is lost.
    let rx = UdpSocket::bind("127.0.0.1:6454").expect("Art-Net port 6454 free on loopback");
    rx.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();

    let (map, universe) = stage();
    let show = StageShow {
        patterns: vec![Pattern::pulse(
            "pulse",
            "Lampen",
            StepUnit::Beat { count: 1.0 },
        )],
        looks: vec![Look {
            id: "puls".into(),
            name: "Puls".into(),
            layers: vec![LookLayer {
                colour: Rgb(255, 0, 0),
                ..LookLayer::new("pulse")
            }],
        }],
        cue_list: CueList {
            cues: vec![Cue {
                id: "P".into(),
                name: "Puls".into(),
                look: "puls".into(),
                go: Go::Now,
            }],
            ..Default::default()
        },
    };
    let cfg = EngineConfig {
        audio: AudioSource::TestSignal {
            style: sc_testgen::Style::Techno,
            bpm: 128.0,
        },
        outputs: vec![OutputConfig {
            id: "lamps".into(),
            name: "LED bars".into(),
            enabled: true,
            latency_ms: 0.0,
            zero_on_disarm: true,
            kind: OutputKind::ArtNet {
                host: "127.0.0.1".into(),
                universe,
            },
        }],
        stage: StageSettings {
            enabled: true,
            map,
            show,
            dmx_outputs: [(universe, "lamps".to_string())].into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let e = Engine::start(cfg).unwrap();

    let end = Instant::now() + Duration::from_secs(12);
    while Instant::now() < end
        && !e.status().is_some_and(|s| {
            s.active_source == Some(SourceKind::Audio) && (s.clock.bpm - 128.0).abs() < 0.3
        })
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        e.status()
            .is_some_and(|s| s.active_source == Some(SourceKind::Audio)),
        "audio did not lock"
    );

    e.command(Command::StageGo("P".into()));
    e.command(Command::ArmAll(true));

    // Three seconds of packets: record the first and the last bar's first
    // channel over time.
    let mut buf = [0u8; 600];
    let mut samples: Vec<(u8, u8, u16)> = Vec::new();
    // Arrival time and first channel, to check the changes against the beat.
    let mut arrivals: Vec<(i64, u8)> = Vec::new();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        let Ok(n) = rx.recv(&mut buf) else { continue };
        if n < 18 || &buf[..8] != b"Art-Net\0" || buf[8..10] != [0x00, 0x50] {
            continue;
        }
        let port_address = buf[14] as u16 | ((buf[15] as u16) << 8);
        let data = &buf[18..n];
        if data.len() >= 192 {
            samples.push((data[0], data[144], port_address));
            arrivals.push((sc_time::now_ns(), data[0]));
        }
    }
    let st = e.status().unwrap();
    assert_eq!(st.stage.cue.as_deref(), Some("P"));

    assert!(
        samples.len() > 30,
        "too few ArtDmx packets: {}",
        samples.len()
    );
    assert!(
        samples.iter().all(|s| s.2 == universe),
        "every packet on the bars' universe"
    );
    // All four bars pulse together, red only: channel 1 is the first bar's
    // red, channel 145 the fourth's.
    assert!(
        samples.iter().all(|s| s.0 == s.1),
        "first and last bar in step"
    );
    assert!(samples.iter().any(|s| s.0 == 255), "lit");
    assert!(samples.iter().any(|s| s.0 == 0), "dark");
    // On, off, on: one change per beat. 128 BPM over 3 s is 6.4 beats.
    let changes = samples.windows(2).filter(|w| w[0].0 != w[1].0).count();
    println!(
        "stage over Art-Net: {} packets, {changes} on/off changes in 3 s",
        samples.len()
    );
    assert!(
        (4..=9).contains(&changes),
        "{changes} changes in 3 s at 128 BPM"
    );
    // On the beat: where each change arrives on the clock's beat grid, in ms
    // after the nearest beat. The first change is the cue taking over, which
    // happens when it is called, not on a beat. A frame goes out at 40 Hz,
    // so a step change can only leave with the first frame after the beat:
    // up to 25 ms late. The median is checked, not every change: a CI macOS
    // VM once delivered one change 100.8 ms late while the other four sat at
    // 7 to 24 ms, a stall of the machine, not of the grid. A show off the
    // grid moves every change, and with it the median (0.3 beat off: about
    // -130 ms).
    let c = &st.clock;
    let after_beat: Vec<f64> = arrivals
        .windows(2)
        .filter(|w| w[0].1 != w[1].1)
        .skip(1)
        .map(|w| {
            let b = c.beat_position + (w[1].0 - c.at_ns) as f64 * c.bpm / 60e9;
            (b - b.round()) * 60e3 / c.bpm
        })
        .collect();
    println!(
        "on/off changes after the beat, ms: {:?}",
        after_beat
            .iter()
            .map(|v| format!("{v:.1}"))
            .collect::<Vec<_>>()
    );
    assert!(after_beat.len() >= 3, "too few changes: {after_beat:?}");
    let mut sorted = after_beat.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = sorted[sorted.len() / 2];
    assert!(
        (-2.0..=30.0).contains(&median),
        "changes off the beat, median {median:.1} ms: {after_beat:?}"
    );
    e.shutdown();
}

/// An output with a latency to compensate sends each message that much before
/// its due time. The stage show must schedule its frames ahead by that much,
/// or every frame is already late when it is queued. 55 ms is the largest
/// latency the default 60 ms lookahead accepts.
#[test]
fn stage_frames_reach_an_output_with_latency_compensation() {
    let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let port = rx.local_addr().unwrap().port();

    let (map, _) = stage();
    let show = StageShow {
        patterns: vec![Pattern::pulse(
            "pulse",
            "Lampen",
            StepUnit::Beat { count: 1.0 },
        )],
        looks: vec![Look {
            id: "puls".into(),
            name: "Puls".into(),
            layers: vec![LookLayer::new("pulse")],
        }],
        cue_list: CueList {
            cues: vec![Cue {
                id: "P".into(),
                name: "Puls".into(),
                look: "puls".into(),
                go: Go::Now,
            }],
            ..Default::default()
        },
    };
    let cfg = EngineConfig {
        audio: AudioSource::TestSignal {
            style: sc_testgen::Style::Techno,
            bpm: 128.0,
        },
        outputs: vec![OutputConfig {
            id: "video".into(),
            name: "Resolume".into(),
            enabled: true,
            latency_ms: 55.0,
            zero_on_disarm: true,
            kind: OutputKind::Osc {
                host: "127.0.0.1".into(),
                port,
            },
        }],
        stage: StageSettings {
            enabled: true,
            map,
            show,
            slice_output: Some("video".into()),
            slice_osc: sc_stage::SliceOsc {
                physical_only: false,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    cfg.validate()
        .expect("55 ms is accepted with the default lookahead");
    let e = Engine::start(cfg).unwrap();
    e.command(Command::StageGo("P".into()));
    e.command(Command::ArmAll(true));

    // The slices are refreshed once a second even when nothing changes, so
    // two seconds must bring packets whether or not the clock runs yet.
    let mut buf = [0u8; 600];
    let mut packets = 0;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) {
        if rx.recv(&mut buf).is_ok() {
            packets += 1;
        }
    }
    let st = e.status().unwrap();
    let out = st.outputs.iter().find(|o| o.id == "video").unwrap();
    println!(
        "stage over OSC with 55 ms latency: {packets} packets, {} dropped late",
        out.dropped_late
    );
    assert_eq!(out.dropped_late, 0, "stage frames dropped as late");
    assert!(packets > 0, "no slice reached the receiver");
    e.shutdown();
}
