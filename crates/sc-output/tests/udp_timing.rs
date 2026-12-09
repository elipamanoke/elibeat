//! Scheduled OSC over UDP: timing accuracy, latency compensation and arming.
use sc_output::{OscArg, OutMsg, OutputConfig, OutputKind, OutputManager};
use std::net::UdpSocket;
use std::time::Duration;

#[test]
fn scheduled_osc_is_sent_on_time_and_only_when_armed() {
    let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    let port = rx.local_addr().unwrap().port();
    let cfg = OutputConfig {
        id: "res".into(),
        name: "Resolume".into(),
        enabled: true,
        latency_ms: 5.0,
        zero_on_disarm: true,
        kind: OutputKind::Osc {
            host: "127.0.0.1".into(),
            port,
        },
    };
    let m = OutputManager::new(&[cfg]);
    std::thread::sleep(Duration::from_millis(50));
    // Disarmed: nothing goes out.
    assert!(!m.send(
        "res",
        sc_time::now_ns(),
        OutMsg::Osc {
            address: "/x".into(),
            args: vec![]
        }
    ));
    let mut buf = [0u8; 512];
    assert!(rx.recv(&mut buf).is_err());

    m.arm("res", true);
    let mut errs = Vec::new();
    for i in 0..40 {
        let due = sc_time::now_ns() + 20_000_000;
        m.send(
            "res",
            due,
            OutMsg::Osc {
                address: "/beat".into(),
                args: vec![OscArg::Int(i)],
            },
        );
        let n = rx.recv(&mut buf).expect("packet");
        let got = sc_time::now_ns();
        assert!(n > 0);
        // Latency compensation: sent 5 ms before `due`.
        errs.push((got - (due - 5_000_000)) as f64 / 1e3);
    }
    errs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = errs[(errs.len() as f64 * 0.95) as usize];
    println!(
        "OSC send-time error: median {:.0} µs, p95 {:.0} µs, max {:.0} µs",
        errs[errs.len() / 2],
        p95,
        errs.last().unwrap()
    );
    assert!(errs[0] > -200.0, "sent too early: {} µs", errs[0]);
    assert!(p95 < 1000.0, "p95 {p95} µs");
    let st = &m.status()[0];
    assert_eq!(st.sent, 40);
    assert!(st.connected);
}
