//! End-to-end show test: simulated CDJ (status + beat packets) + simulated
//! dbserver → engine fetches the track metadata → show cue / track trigger
//! fire OSC at the right beats.

use sc_djlink::DjLinkConfig;
use sc_djlink::dbserver_mock::MockDbServer;
use sc_djlink::simulator::{SimPlayer, Simulator};
use sc_engine::{Command, Engine, EngineConfig, MetadataSettings};
use sc_events::{Action, ArgValue};
use sc_output::{OutputConfig, OutputKind};
use sc_show::{Show, ShowCue, TrackMatch, TrackTrigger};
use sc_track::{BeatGrid, GridBeat, TrackData, TrackMeta};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

fn track() -> TrackData {
    TrackData {
        meta: TrackMeta {
            rekordbox_id: 5,
            title: "Show Track".into(),
            artist: "Sim".into(),
            duration_s: 200,
            tempo: 150.0,
            ..Default::default()
        },
        grid: Some(BeatGrid::new(
            (0..500)
                .map(|i| GridBeat {
                    beat_in_bar: (i % 4 + 1) as u8,
                    tempo_x100: 15000,
                    time_ms: i * 400,
                })
                .collect(),
        )),
        ..Default::default()
    }
}

fn osc(addr: &str, args: Vec<ArgValue>) -> Action {
    Action::Osc {
        output: "osc".into(),
        address: addr.into(),
        args,
    }
}

fn address(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

#[test]
fn show_cue_fires_on_track_beats() {
    let t = track();
    let sig = t.meta.signature();
    let mut tracks = HashMap::new();
    tracks.insert(5, t);
    let db = MockDbServer::start(IpAddr::V4(Ipv4Addr::LOCALHOST), 3, tracks).unwrap();

    let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    let port = rx.local_addr().unwrap().port();

    let cfg = EngineConfig {
        djlink: DjLinkConfig {
            enabled: true,
            bind: Ipv4Addr::LOCALHOST,
            port_announce: 0,
            port_beat: 0,
            port_status: 0,
            latency_ms: 0.0,
            ..Default::default()
        },
        metadata: MetadataSettings {
            enabled: true,
            query_port: db.port_query_addr.port(),
        },
        outputs: vec![OutputConfig {
            id: "osc".into(),
            name: "test".into(),
            enabled: true,
            latency_ms: 0.0,
            zero_on_disarm: false,
            kind: OutputKind::Osc {
                host: "127.0.0.1".into(),
                port,
            },
        }],
        show: Show {
            cues: vec![ShowCue {
                id: "drop".into(),
                name: "Drop".into(),
                enabled: true,
                track: sig.clone(),
                start_beat: 9,
                end_beat: 13,
                filter: Default::default(),
                entered: vec![],
                started: vec![osc("/drop/start", vec![ArgValue::TrackTitle])],
                beat: vec![osc("/drop/beat", vec![ArgValue::TrackBeat])],
                ended: vec![osc("/drop/end", vec![])],
                exited: vec![],
            }],
            track_triggers: vec![TrackTrigger {
                id: "tt".into(),
                name: "Any track".into(),
                enabled: true,
                filter: Default::default(),
                track: TrackMatch::TitleContains("show".into()),
                loaded: vec![osc("/track/loaded", vec![ArgValue::TrackTitle])],
                started: vec![],
                stopped: vec![],
                unloaded: vec![],
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    let e = Engine::start(cfg).unwrap();
    e.command(Command::ArmAll(true));
    let st = e.status();
    let st = st.or_else(|| {
        std::thread::sleep(Duration::from_millis(100));
        e.status()
    });
    let ports = st.unwrap().djlink.bound_ports;
    let beat: SocketAddr = (Ipv4Addr::LOCALHOST, ports[1]).into();
    let status: SocketAddr = (Ipv4Addr::LOCALHOST, ports[2]).into();
    // Player 3 at 150 BPM: beat 9 is reached after 8 beats = 3.2 s (+0.5 s start).
    let sim = Simulator::start(
        vec![SimPlayer {
            device: 3,
            bpm: 150.0,
            pitch: 1.0,
            master: true,
            track_id: 5,
            start_s: 0.5,
            stop_s: None,
        }],
        beat,
        Some(status),
        false,
    )
    .unwrap();

    let t0 = Instant::now();
    let mut got: Vec<(f64, String)> = Vec::new();
    let mut buf = [0u8; 512];
    while t0.elapsed() < Duration::from_secs(7) {
        if let Ok(n) = rx.recv(&mut buf) {
            got.push((t0.elapsed().as_secs_f64(), address(&buf[..n])));
        }
    }
    sim.stop();
    let st = e.status().unwrap();
    println!("{got:?}");
    let p = st.players.iter().find(|p| p.player == 3).expect("player 3");
    assert_eq!(p.metadata, "ok", "{:?}", p.error);
    assert_eq!(p.title, "Show Track");
    assert!(p.has_grid);
    assert!(e.track(3).is_some());

    let names: Vec<&str> = got.iter().map(|g| g.1.as_str()).collect();
    assert_eq!(names.first(), Some(&"/track/loaded"), "{names:?}");
    let start = names
        .iter()
        .position(|n| *n == "/drop/start")
        .expect("cue started");
    assert_eq!(
        &names[start..start + 6],
        [
            "/drop/start",
            "/drop/beat",
            "/drop/beat",
            "/drop/beat",
            "/drop/beat",
            "/drop/end"
        ]
    );
    // the four cue beats are one beat (400 ms) apart
    let times: Vec<f64> = got[start + 1..start + 5].iter().map(|g| g.0).collect();
    for w in times.windows(2) {
        let d = (w[1] - w[0]) * 1000.0;
        assert!((d - 400.0).abs() < 30.0, "beat spacing {d} ms");
    }
    assert!(st.show.fired_total >= 7);
    e.shutdown();
}
