//! A sequencer with two lanes, each sending its own OSC address to the same
//! output (two Resolume clips on one layer): both addresses must reach the
//! wire, over real UDP, through the whole engine.
//!
//! The sequencer is built from the JSON the desktop app saves, so the test
//! covers what the app actually sends to the engine.

use sc_engine::{AudioSource, Command, Engine, EngineConfig};
use sc_output::{OutputConfig, OutputKind};
use std::collections::BTreeMap;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

/// OSC address of one message, or of every message in a bundle.
fn addresses(p: &[u8], out: &mut Vec<String>) {
    if p.starts_with(b"#bundle\0") {
        let mut i = 16;
        while i + 4 <= p.len() {
            let n = u32::from_be_bytes(p[i..i + 4].try_into().unwrap()) as usize;
            i += 4;
            if i + n > p.len() {
                break;
            }
            addresses(&p[i..i + n], out);
            i += n;
        }
    } else if let Some(end) = p.iter().position(|&b| b == 0) {
        out.push(String::from_utf8_lossy(&p[..end]).into_owned());
    }
}

#[test]
fn two_lanes_send_two_resolume_clips_on_the_same_steps() {
    let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let port = rx.local_addr().unwrap().port();

    let clip = |n: u32| {
        serde_json::json!({ "type": "osc", "output": "resolume",
            "address": format!("/composition/layers/1/clips/{n}/connect"),
            "args": [{ "type": "int", "value": 1 }] })
    };
    // As the desktop app saves it: one step per beat, every step on in both lanes.
    let seqs: Vec<sc_seq::Sequencer> = serde_json::from_value(serde_json::json!([{
        "id": "seq1", "name": "Sequencer 1", "enabled": true, "steps_per_beat": 1,
        "chain": "loop", "auto_start": true,
        "lanes": [
            { "id": "l1", "name": "Lane 1", "mute": false, "actions": [clip(2)], "envelope": null },
            { "id": "l2", "name": "Lane 2", "mute": false, "actions": [clip(4)], "envelope": null }
        ],
        "patterns": [{ "id": "p1", "name": "A", "length": 4, "repeats": 4,
            "steps": { "l1": [1, 1, 1, 1], "l2": [1, 1, 1, 1] } }]
    }]))
    .unwrap();

    let cfg = EngineConfig {
        audio: AudioSource::TestSignal {
            style: sc_testgen::Style::Techno,
            bpm: 128.0,
        },
        outputs: vec![OutputConfig {
            id: "resolume".into(),
            name: "Resolume Arena".into(),
            enabled: true,
            latency_ms: 0.0,
            zero_on_disarm: true,
            kind: OutputKind::Osc {
                host: "127.0.0.1".into(),
                port,
            },
        }],
        sequencers: seqs,
        ..Default::default()
    };
    let e = Engine::start(cfg).unwrap();
    e.command(Command::ArmAll(true));

    // The analyser needs a few seconds of the test signal before the clock
    // locks; the sequencer starts on the bar after that.
    let lock_by = Instant::now() + Duration::from_secs(30);
    while !matches!(e.snapshot().status, sc_types::SyncStatus::Locked) {
        assert!(Instant::now() < lock_by, "clock never locked");
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut buf = [0u8; 2048];
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    // Eight seconds at 128 BPM: about 17 beats, at least two bars of them sent.
    let until = Instant::now() + Duration::from_secs(8);
    // The monitor records sent messages while it is polled, as the UI does.
    let mut monitored: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut since = 0;
    while Instant::now() < until {
        let page = e.monitor.poll(since);
        since = page.next;
        for m in page.entries {
            *monitored.entry((m.origin, m.address)).or_default() += 1;
        }
        let Ok(n) = rx.recv(&mut buf) else { continue };
        let mut a = Vec::new();
        addresses(&buf[..n], &mut a);
        for x in a {
            *seen.entry(x).or_default() += 1;
        }
    }
    // What the app shows per lane: the lane's own last message, taken.
    let st = e.status().unwrap();
    let last = |lane: &str| {
        let v = &st.last_sent[&format!("seq:seq1:{lane}")];
        (v.output.as_str(), v.address.as_str(), v.ok)
    };
    assert_eq!(
        last("l1"),
        ("resolume", "/composition/layers/1/clips/2/connect", true)
    );
    assert_eq!(
        last("l2"),
        ("resolume", "/composition/layers/1/clips/4/connect", true)
    );
    e.shutdown();
    println!("received: {seen:?}");
    let two = seen
        .get("/composition/layers/1/clips/2/connect")
        .copied()
        .unwrap_or(0);
    let four = seen
        .get("/composition/layers/1/clips/4/connect")
        .copied()
        .unwrap_or(0);
    assert!(two >= 8, "lane 1 sends clip 2 on every beat: {seen:?}");
    assert_eq!(
        four, two,
        "lane 2 sends clip 4 as often as lane 1: {seen:?}"
    );
    // The monitor saw each lane's address under that lane, and nothing else.
    println!("monitored: {monitored:?}");
    let mon = |lane: &str, clip: u32| {
        monitored
            .get(&(
                format!("seq:seq1:{lane}"),
                format!("/composition/layers/1/clips/{clip}/connect"),
            ))
            .copied()
            .unwrap_or(0)
    };
    assert!(mon("l1", 2) >= two, "{monitored:?}");
    assert!(mon("l2", 4) >= four, "{monitored:?}");
    assert_eq!(mon("l1", 4) + mon("l2", 2), 0, "{monitored:?}");
}
