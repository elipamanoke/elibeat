//! Switching the stage show off must not leave the lamps on its last frame.
//!
//! The output keeps each universe in a buffer and refreshes it at least once a
//! second, so whatever the show wrote last stays on the wire until something
//! overwrites it. Own file (own test binary): Art-Net has a fixed port, and
//! test binaries run one after another.

use sc_engine::{AudioSource, Command, Engine, EngineConfig, StageSettings};
use sc_output::{OutputConfig, OutputKind};
use sc_stage::stage::{ElementKind, Group, GroupOrder, Selector};
use sc_stage::{
    AdvancedOutput, Cue, CueList, Go, Look, LookLayer, Pattern, StageMap, StageShow, Step,
    StepUnit, Target,
};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

const FOUR: &str = include_str!("../../sc-stage/tests/fixtures/kosmos_lumiverse_4.xml");

#[test]
fn switching_the_show_off_turns_its_lamps_off() {
    let rx = UdpSocket::bind("127.0.0.1:6454").expect("Art-Net port 6454 free on loopback");
    rx.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();

    let mut map = StageMap::from_advanced_output(&AdvancedOutput::parse(FOUR).unwrap());
    let fixtures: Vec<(String, u16)> = map
        .elements
        .iter()
        .filter_map(|e| match e.kind {
            ElementKind::Fixture { universe, .. } => Some((e.id.clone(), universe)),
            _ => None,
        })
        .collect();
    let universe = fixtures[0].1;
    map.groups.push(Group {
        name: "Lampen".into(),
        selector: Selector::Ids {
            ids: fixtures.into_iter().map(|f| f.0).collect(),
        },
        order: GroupOrder::FileOrder,
        cyclic: false,
    });
    // One step, all bars on: the frame is lit whatever the clock does.
    let mut on = Pattern::new("on", "on", StepUnit::Beat { count: 1.0 });
    on.steps = vec![Step::on(vec![Target::Group {
        name: "Lampen".into(),
    }])];
    let show = StageShow {
        patterns: vec![on],
        looks: vec![Look {
            id: "an".into(),
            name: "an".into(),
            layers: vec![LookLayer::new("on")],
        }],
        cue_list: CueList {
            cues: vec![Cue {
                id: "P".into(),
                name: "an".into(),
                look: "an".into(),
                go: Go::Now,
            }],
            ..Default::default()
        },
    };
    let stage = StageSettings {
        enabled: true,
        map,
        show,
        dmx_outputs: [(universe, "lamps".to_string())].into(),
        ..Default::default()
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
        stage: stage.clone(),
        ..Default::default()
    };
    let e = Engine::start(cfg).unwrap();
    e.command(Command::StageGo("P".into()));
    e.command(Command::ArmAll(true));

    // First bar's red channel, from every ArtDmx packet until `until`.
    let mut buf = [0u8; 600];
    let mut read = |until: Instant| {
        let mut seen = Vec::new();
        while Instant::now() < until {
            let Ok(n) = rx.recv(&mut buf) else { continue };
            if n >= 19 && &buf[..8] == b"Art-Net\0" && buf[8..10] == [0x00, 0x50] {
                seen.push(buf[18]);
            }
        }
        seen
    };
    let lit = read(Instant::now() + Duration::from_secs(1));
    assert!(lit.contains(&255), "the show lights the bars: {lit:?}");

    e.command(Command::SetStage(Box::new(StageSettings {
        enabled: false,
        ..stage
    })));
    // Let the switch land, then watch long enough for a keep-alive refresh.
    read(Instant::now() + Duration::from_millis(200));
    let after = read(Instant::now() + Duration::from_millis(1500));
    println!(
        "after switching off: {} packets, first bar {:?}",
        after.len(),
        after.last()
    );
    assert!(
        !after.is_empty(),
        "the output keeps refreshing the universe"
    );
    assert!(
        after.iter().all(|&v| v == 0),
        "show off, bars still lit: {after:?}"
    );
    e.shutdown();
}
