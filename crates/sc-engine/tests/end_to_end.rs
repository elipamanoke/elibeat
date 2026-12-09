//! End-to-end: synthetic audio + simulated Pro DJ Link → engine → OSC over UDP.
//!
//! Verifies: audio lock, failover to DJ Link by priority, safe arming,
//! and that beat-triggered OSC arrives on the clock's beat grid.
use sc_djlink::DjLinkConfig;
use sc_djlink::simulator::{SimPlayer, Simulator};
use sc_engine::{AudioSource, Command, Engine, EngineConfig};
use sc_events::{Action, ArgValue, Condition, Quantize, TriggerRule};
use sc_output::{OutputConfig, OutputKind};
use sc_types::SourceKind;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

fn wait_for(e: &Engine, secs: f64, pred: impl Fn(&sc_engine::EngineStatus) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        if e.status().is_some_and(|s| pred(&s)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn audio_then_djlink_failover_with_osc_output() {
    let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let port = rx.local_addr().unwrap().port();
    let cfg = EngineConfig {
        audio: AudioSource::TestSignal {
            style: sc_testgen::Style::Techno,
            bpm: 128.0,
        },
        djlink: DjLinkConfig {
            enabled: true,
            bind: Ipv4Addr::LOCALHOST,
            port_announce: 0,
            port_beat: 0,
            port_status: 0,
            latency_ms: 0.0,
            ..Default::default()
        },
        outputs: vec![OutputConfig {
            id: "osc".into(),
            name: "test".into(),
            enabled: true,
            latency_ms: 0.0,
            zero_on_disarm: true,
            kind: OutputKind::Osc {
                host: "127.0.0.1".into(),
                port,
            },
        }],
        rules: vec![TriggerRule {
            id: "beat".into(),
            name: "beat".into(),
            enabled: true,
            condition: Condition::EveryNBeats { n: 1, offset: 0 },
            actions: vec![Action::Osc {
                output: "osc".into(),
                address: "/beat".into(),
                args: vec![ArgValue::BeatInBar],
            }],
            priority: 0,
            exclusive_group: None,
            quantize: Quantize::Off,
            grace_ms: 0.0,
            offset_ms: 0.0,
            cooldown_ms: 0.0,
        }],
        ..Default::default()
    };
    let e = Engine::start(cfg).unwrap();

    // 1. Audio analysis locks.
    assert!(
        wait_for(&e, 12.0, |s| s.active_source == Some(SourceKind::Audio)
            && (s.clock.bpm - 128.0).abs() < 0.3),
        "audio did not lock: {:?}",
        e.status()
            .map(|s| (s.active_source, s.clock.bpm, s.audio.bpm, s.audio.error))
    );

    // 2. Outputs are disarmed: nothing arrives.
    let mut buf = [0u8; 256];
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(700) {
        assert!(rx.recv(&mut buf).is_err(), "disarmed output sent data");
    }

    // 3. Armed: one packet per beat, on the grid.
    e.command(Command::ArmAll(true));
    let mut arrivals = Vec::new();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(4) {
        if rx.recv(&mut buf).is_ok() {
            arrivals.push(sc_time::now_ns());
        }
    }
    let period = 60e9 / 128.0;
    let iv: Vec<f64> = arrivals
        .windows(2)
        .map(|w| (w[1] - w[0]) as f64 - period)
        .collect();
    let worst = iv.iter().fold(0.0f64, |a, &x| a.max(x.abs())) / 1e6;
    println!(
        "audio-driven OSC beats: {} packets, worst interval error {worst:.2} ms",
        arrivals.len()
    );
    assert!(arrivals.len() >= 7, "{}", arrivals.len());
    assert!(worst < 4.0, "interval error {worst} ms");

    // 4. DJ Link appears → higher priority → takes over at its tempo.
    let st = e.status().unwrap();
    let beat: SocketAddr = (Ipv4Addr::LOCALHOST, st.djlink.bound_ports[1]).into();
    let sim = Simulator::start(
        vec![SimPlayer {
            device: 3,
            bpm: 126.0,
            pitch: 1.0,
            master: true,
            track_id: 5,
            start_s: 0.0,
            stop_s: None,
        }],
        beat,
        None,
        false,
    )
    .unwrap();
    assert!(
        wait_for(&e, 6.0, |s| s.active_source == Some(SourceKind::DjLink)
            && (s.clock.bpm - 126.0).abs() < 0.2),
        "DJ Link did not take over: {:?}",
        e.status().map(|s| (s.active_source, s.clock.bpm))
    );
    // 5. DJ Link stops → fails back to audio without stopping the clock.
    sim.stop();
    assert!(
        wait_for(&e, 6.0, |s| s.active_source == Some(SourceKind::Audio)),
        "no failback: {:?}",
        e.status().map(|s| s.active_source)
    );
    let st = e.status().unwrap();
    assert!(st.outputs[0].sent > 0);
    assert!(st.metrics.wake_late_mean_us < 2000.0, "{:?}", st.metrics);
    println!("core metrics: {:?}", st.metrics);
    e.shutdown();
}
