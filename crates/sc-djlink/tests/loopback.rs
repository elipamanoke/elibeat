//! End-to-end: simulator → UDP loopback → listener → state → observations.
use sc_djlink::simulator::{SimPlayer, Simulator};
use sc_djlink::{DjLinkConfig, DjLinkListener, DjLinkState, MasterMode};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

#[test]
fn simulated_players_over_udp() {
    let cfg = DjLinkConfig {
        bind: Ipv4Addr::LOCALHOST,
        port_announce: 0,
        port_beat: 0,
        port_status: 0,
        ..Default::default()
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let l = DjLinkListener::start(&cfg, tx);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    let beat: SocketAddr = (Ipv4Addr::LOCALHOST, l.bound[1]).into();
    let status: SocketAddr = (Ipv4Addr::LOCALHOST, l.bound[2]).into();
    let players = vec![
        SimPlayer {
            device: 1,
            bpm: 126.0,
            pitch: 1.0,
            master: false,
            track_id: 11,
            start_s: 0.0,
            stop_s: Some(1.6),
        },
        SimPlayer {
            device: 2,
            bpm: 126.0,
            pitch: 1.0,
            master: true,
            track_id: 22,
            start_s: 0.2,
            stop_s: None,
        },
    ];
    let sim = Simulator::start(players, beat, Some(status), false).unwrap();
    let mut st = DjLinkState::new(MasterMode::Auto, 0.0);
    let mut obs = Vec::new();
    let end = std::time::Instant::now() + Duration::from_millis(3000);
    while std::time::Instant::now() < end {
        if let Ok(r) = rx.recv_timeout(Duration::from_millis(20)) {
            if let Some(o) = st.handle(r.recv_ns, Some(r.src.ip()), &r.packet) {
                obs.push(o);
            }
        }
        st.tick(sc_time::now_ns());
    }
    let sent = sim.stop();
    assert!(sent > 8);
    // Status packets announce player 2 as tempo master → all observations from 2.
    assert!(obs.len() >= 5, "observations {}", obs.len());
    assert!(obs.iter().skip(1).all(|o| o.channel == 2));
    // Inter-beat intervals at the receiver: 60/126 s, jitter < 2 ms over loopback.
    let p = 60e9 / 126.0;
    let mut worst = 0.0f64;
    for w in obs.windows(2).skip(1) {
        let d = (w[1].beat_time_ns - w[0].beat_time_ns) as f64;
        worst = worst.max((d - p).abs());
    }
    println!("beat interval jitter over loopback: {:.0} µs", worst / 1e3);
    assert!(worst < 2e6, "jitter {worst} ns");
    assert_eq!(st.players.get(&2).and_then(|p| p.track_id), Some(22));
    assert!(st.players.get(&2).unwrap().has_status);
}
