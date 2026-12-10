use super::*;
use profiles::Led;
use sc_events::ArgValue;

fn snap() -> ClockSnapshot {
    let mut s = ClockSnapshot::idle(0);
    s.bpm = 128.0;
    s.beats_per_bar = 4;
    s
}

fn setup(profile: &str, bindings: Vec<Binding>) -> ControllerSetup {
    ControllerSetup {
        id: "c1".into(),
        name: "Test".into(),
        enabled: true,
        profile: profile.into(),
        in_port: "x".into(),
        out_port: String::new(),
        lcxl_template: 8,
        flip_grid: false,
        learned: BTreeMap::new(),
        bindings,
    }
}

fn bind(control: &str) -> Binding {
    Binding {
        control: control.into(),
        label: "Clip".into(),
        color: "#ff0000".into(),
        feedback: Feedback::Press,
        commands: vec![],
        press: vec![],
        release: vec![],
        values: vec![],
    }
}

#[test]
fn profiles_match_the_vendor_documents() {
    let mini = profiles::apc_mini_mk2();
    let pad = |id: &str| mini.controls.iter().find(|c| c.id == id).unwrap().clone();
    // Pad 0x00 bottom-left, 0x3F top-right.
    assert_eq!((pad("pad0").x, pad("pad0").y), (0.0, 7.0));
    assert_eq!((pad("pad63").x, pad("pad63").y), (7.0, 0.0));
    assert_eq!(
        pad("track1").input,
        Some(MidiIn::Note {
            channel: Some(0),
            note: 0x64
        })
    );
    assert_eq!(
        pad("scene8").input,
        Some(MidiIn::Note {
            channel: Some(0),
            note: 0x77
        })
    );
    assert_eq!(
        pad("fader9").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 0x38
        })
    );

    let lpx = profiles::launchpad_x();
    let p = |id: &str| lpx.controls.iter().find(|c| c.id == id).unwrap().clone();
    assert_eq!(p("pad11").y, 8.0); // bottom-left
    assert_eq!(p("pad81").y, 1.0); // upper-left of the grid
    assert_eq!(
        p("cc19").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 19
        })
    );
    assert_eq!(p("cc91").led, Led::LpxRgb { index: 91 });

    let apc = profiles::apc40_mk2();
    let a = |id: &str| apc.controls.iter().find(|c| c.id == id).unwrap().clone();
    assert_eq!(
        a("clip40").input,
        Some(MidiIn::Note {
            channel: Some(0),
            note: 0x27
        })
    );
    assert_eq!(
        a("scene5").input,
        Some(MidiIn::Note {
            channel: Some(0),
            note: 0x56
        })
    );
    assert_eq!(
        a("n30t8").input,
        Some(MidiIn::Note {
            channel: Some(7),
            note: 0x30
        })
    );
    assert_eq!(
        a("fader3").input,
        Some(MidiIn::Cc {
            channel: Some(2),
            cc: 0x07
        })
    );

    let xl = profiles::launch_control_xl();
    assert!(xl.controls.iter().all(|c| c.input.is_none()));
    assert_eq!(
        xl.controls.iter().find(|c| c.id == "nav4").unwrap().led,
        Led::LcxlIndex { index: 47 }
    );
    // Ids are unique per profile.
    for p in profiles::all() {
        let ids: BTreeSet<_> = p.controls.iter().map(|c| &c.id).collect();
        assert_eq!(ids.len(), p.controls.len(), "{}", p.id);
    }
}

#[test]
fn led_messages_follow_the_documents() {
    // APC mini mk2 example "96 00 05" = pad 1 solid red at 100 %.
    let mut out = Vec::new();
    led::encode(
        &Led::AkaiRgb {
            channel: 6,
            note: 0,
        },
        0xff0000,
        8,
        &mut out,
    );
    assert_eq!(out[0], vec![0x96, 0x00, 0x05]);
    // Orange example "96 00 09" (#FF5400).
    out.clear();
    led::encode(
        &Led::AkaiRgb {
            channel: 6,
            note: 0,
        },
        0xff5400,
        8,
        &mut out,
    );
    assert_eq!(out[0], vec![0x96, 0x00, 0x09]);
    // Single LEDs: 90 64 01 on, 00 off.
    out.clear();
    led::encode(
        &Led::AkaiSingle {
            channel: 0,
            note: 0x64,
            color: 0xff0000,
        },
        0xff0000,
        8,
        &mut out,
    );
    led::encode(
        &Led::AkaiSingle {
            channel: 0,
            note: 0x64,
            color: 0xff0000,
        },
        0,
        8,
        &mut out,
    );
    assert_eq!(out, vec![vec![0x90, 0x64, 1], vec![0x90, 0x64, 0]]);
    // Launchpad X RGB SysEx, components halved to 0–127.
    out.clear();
    led::encode(&Led::LpxRgb { index: 11 }, 0xff8000, 8, &mut out);
    assert_eq!(
        out[0],
        vec![0xf0, 0, 0x20, 0x29, 2, 0x0c, 3, 3, 11, 127, 64, 0, 0xf7]
    );
    // Launch Control XL: table values Off 12, Red full 15, Green full 60, Amber full 63.
    assert_eq!(led::lcxl_value(0), 12);
    assert_eq!(led::lcxl_value(0xff0000), 15);
    assert_eq!(led::lcxl_value(0x00ff00), 60);
    assert_eq!(led::lcxl_value(0xffff00), 63);
    out.clear();
    led::encode(&Led::LcxlIndex { index: 24 }, 0x00ff00, 8, &mut out);
    assert_eq!(
        out[0],
        vec![0xf0, 0, 0x20, 0x29, 2, 0x11, 0x78, 8, 24, 60, 0xf7]
    );
    // Init: APC40 Introduction with mode 0x42, Launchpad X programmer mode.
    assert_eq!(
        led::init_messages("apc40_mk2")[0][..8],
        [0xf0, 0x47, 0x7f, 0x29, 0x60, 0, 4, 0x42]
    );
    assert_eq!(
        led::init_messages("launchpad_x")[0],
        vec![0xf0, 0, 0x20, 0x29, 2, 0x0c, 0x0e, 1, 0xf7]
    );
}

#[test]
fn one_button_drives_two_programs_and_a_command() {
    let mut b = bind("pad0");
    b.commands = vec![ControlCommand::SeqToggle { id: "seq1".into() }];
    b.press = vec![
        Action::Osc {
            output: "resolume".into(),
            address: "/composition/layers/1/clips/2/connect".into(),
            args: vec![ArgValue::Int(1)],
        },
        Action::MidiNote {
            output: "onyx".into(),
            channel: 1,
            note: 60,
            velocity: 127,
            length_ms: 30.0,
        },
    ];
    let mut e = ControlEngine::new(vec![setup("apc_mini_mk2", vec![b])]);
    let (mut out, mut ev) = (Vec::new(), Vec::new());
    e.handle("c1", &[0x90, 0x00, 0x7f], &snap(), 1000, &mut out, &mut ev);
    assert_eq!(
        out[0],
        Effect::Command(ControlCommand::SeqToggle { id: "seq1".into() })
    );
    let sends: Vec<_> = out
        .iter()
        .filter_map(|x| {
            if let Effect::Send(s) = x {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(sends.len(), 3); // OSC + note on + note off
    assert_eq!(sends[0].output, "resolume");
    assert!(sends.iter().all(|s| s.due_ns >= 1000));
    assert_eq!(ev[0].control.as_deref(), Some("pad0"));
    // Release: nothing bound on release.
    out.clear();
    e.handle("c1", &[0x80, 0x00, 0x00], &snap(), 2000, &mut out, &mut ev);
    assert!(out.is_empty());
}

#[test]
fn faders_scale_values() {
    let mut b = bind("fader1");
    b.values = vec![
        ValueTarget {
            output: "resolume".into(),
            target: ValueKind::Osc {
                address: "/composition/layers/1/video/opacity".into(),
            },
            min: 0.0,
            max: 1.0,
        },
        ValueTarget {
            output: "dmx".into(),
            target: ValueKind::Dmx { channel: 10 },
            min: 0.0,
            max: 0.5,
        },
    ];
    let mut e = ControlEngine::new(vec![setup("apc_mini_mk2", vec![b])]);
    let (mut out, mut ev) = (Vec::new(), Vec::new());
    e.handle("c1", &[0xb0, 0x30, 127], &snap(), 0, &mut out, &mut ev);
    match &out[0] {
        Effect::Send(s) => assert_eq!(
            s.msg,
            OutMsg::Osc {
                address: "/composition/layers/1/video/opacity".into(),
                args: vec![OscArg::Float(1.0)]
            }
        ),
        x => panic!("{x:?}"),
    }
    match &out[1] {
        Effect::Send(s) => assert_eq!(
            s.msg,
            OutMsg::Dmx {
                channel: 10,
                values: vec![128]
            }
        ),
        x => panic!("{x:?}"),
    }
}

#[test]
fn learn_stores_the_received_message() {
    let mut e = ControlEngine::new(vec![setup("launch_control_xl", vec![bind("focus1")])]);
    assert!(e.learn("c1", Some("focus1".into())));
    let (mut out, mut ev) = (Vec::new(), Vec::new());
    e.handle("c1", &[0x98, 41, 127], &snap(), 0, &mut out, &mut ev);
    assert_eq!(
        out,
        vec![Effect::Learned {
            controller: "c1".into(),
            control: Some("focus1".into()),
            input: MidiIn::Note {
                channel: Some(8),
                note: 41
            }
        }]
    );
    assert_eq!(
        e.learned("c1").unwrap()["focus1"],
        MidiIn::Note {
            channel: Some(8),
            note: 41
        }
    );
    // Now the control works.
    out.clear();
    e.handle("c1", &[0x98, 41, 127], &snap(), 0, &mut out, &mut ev);
    assert_eq!(ev.last().unwrap().control.as_deref(), Some("focus1"));
}

#[test]
fn leds_show_binding_colour_and_only_send_changes() {
    let mut b = bind("pad0");
    b.color = "#ff0000".into();
    let mut b2 = bind("pad1");
    b2.feedback = Feedback::SeqPattern {
        id: "s".into(),
        pattern: 1,
    };
    b2.color = "#00ff00".into();
    let mut e = ControlEngine::new(vec![setup("apc_mini_mk2", vec![b, b2])]);
    let mut fb = FeedbackState {
        running: true,
        beat_phase: 0.1,
        ..Default::default()
    };
    let mut out = Vec::new();
    e.leds(&fb, 0, true, &mut out);
    assert_eq!(out.len(), 64 + 16); // every LED once
    let pad0 = out.iter().find(|(_, m)| m[1] == 0).unwrap();
    assert_eq!(pad0.1[0], 0x96);
    assert_ne!(pad0.1[2], 0); // dim red, not black
    out.clear();
    e.leds(&fb, 1, false, &mut out);
    assert!(out.is_empty(), "no change, nothing sent");
    // Queued pattern blinks with the beat.
    fb.seqs = vec![sc_seq::SeqStatus {
        id: "s".into(),
        running: true,
        position: None,
        queued: Some(1),
    }];
    e.leds(&fb, 2, false, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1[2], led::akai_index(0x00ff00));
    out.clear();
    fb.beat_phase = 0.7;
    e.leds(&fb, 3, false, &mut out);
    assert_eq!(out[0].1[2], 0);
}

#[test]
fn validation_and_json() {
    let mut s = setup("apc40_mk2", vec![bind("clip1"), bind("clip1")]);
    assert!(s.validate().is_err());
    s.bindings.pop();
    assert!(s.validate().is_ok());
    s.bindings[0].control = "nope".into();
    assert!(s.validate().is_err());
    let j = r#"{"id":"a","name":"APC","profile":"apc_mini_mk2","in_port":"APC mini mk2",
        "bindings":[{"control":"pad5","commands":[{"cmd":"tap"}],
        "press":[{"type":"osc","output":"o","address":"/x"}]}]}"#;
    let c: ControllerSetup = serde_json::from_str(j).unwrap();
    assert_eq!(c.lcxl_template, 8);
    assert_eq!(c.bindings[0].color, "#3fe0ff");
    assert!(c.validate().is_ok());
}

/// Launch Control XL 3 (programmer's reference guide v1.0) and Launch Control 3
/// (programmer's reference guide v1.1): numbers as printed in the documents.
#[test]
fn launch_control_3_family_follows_the_documents() {
    let x = profiles::launch_control_xl3();
    let p = |id: &str| x.controls.iter().find(|c| c.id == id).unwrap().clone();
    // p.9: encoders 13–36 and faders 5–12 on channel 16, buttons 37–52 on channel 1.
    assert_eq!(
        p("enc13").input,
        Some(MidiIn::Cc {
            channel: Some(15),
            cc: 13
        })
    );
    assert_eq!(
        p("enc36").input,
        Some(MidiIn::Cc {
            channel: Some(15),
            cc: 36
        })
    );
    assert_eq!(
        p("fader1").input,
        Some(MidiIn::Cc {
            channel: Some(15),
            cc: 5
        })
    );
    assert_eq!(
        p("fader8").input,
        Some(MidiIn::Cc {
            channel: Some(15),
            cc: 12
        })
    );
    assert_eq!(
        p("btn37").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 37
        })
    );
    assert_eq!(
        p("btn52").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 52
        })
    );
    assert_eq!(
        p("page_up").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 106
        })
    );
    assert_eq!(
        p("track_left").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 103
        })
    );
    assert_eq!(
        p("record").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 118
        })
    );
    assert_eq!(
        p("play").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 116
        })
    );
    assert_eq!(
        p("function").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 104
        })
    );
    // Shift reports on channel 7 (feature control CC 3Fh); Mode has no message.
    assert_eq!(
        p("shift").input,
        Some(MidiIn::Cc {
            channel: Some(6),
            cc: 63
        })
    );
    assert_eq!(p("mode").input, None);
    assert_eq!(x.controls.len(), 24 + 8 + 16 + 11);
    // p.8 DAW mode on/off; p.12 RGB colour SysEx.
    assert_eq!(
        led::init_messages("launch_control_xl3"),
        vec![vec![0x9f, 0x0c, 0x7f]]
    );
    assert_eq!(
        led::exit_messages("launch_control_xl3"),
        vec![vec![0x9f, 0x0c, 0x00]]
    );
    let mut out = Vec::new();
    led::encode(&p("btn37").led, 0xff8000, 8, &mut out);
    assert_eq!(
        out[0],
        vec![0xf0, 0, 0x20, 0x29, 2, 0x15, 1, 0x53, 37, 127, 64, 0, 0xf7]
    );
    assert_eq!(p("fader1").led, Led::None);

    let l = profiles::launch_control_3();
    let q = |id: &str| l.controls.iter().find(|c| c.id == id).unwrap().clone();
    // Launch Control 3 programmer's reference guide v1.1, DAW mode.
    // p.9: encoders CC 13–28 on channel 16, buttons CC 37–44 on channel 1,
    // Shift on channel 7 (feature control CC 3Fh, p.17).
    assert_eq!(
        q("enc13").input,
        Some(MidiIn::Cc {
            channel: Some(15),
            cc: 13
        })
    );
    assert_eq!(
        q("enc28").input,
        Some(MidiIn::Cc {
            channel: Some(15),
            cc: 28
        })
    );
    assert_eq!(
        q("btn37").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 37
        })
    );
    assert_eq!(
        q("btn44").input,
        Some(MidiIn::Cc {
            channel: Some(0),
            cc: 44
        })
    );
    assert_eq!(
        q("shift").input,
        Some(MidiIn::Cc {
            channel: Some(6),
            cc: 63
        })
    );
    // Page, Track, Function and Mode have no number in the document: learned.
    for id in [
        "page_up",
        "page_down",
        "track_left",
        "track_right",
        "function",
        "mode",
    ] {
        assert_eq!(q(id).input, None, "{id}");
        assert_eq!(q(id).led, Led::None, "{id}");
    }
    assert_eq!(
        q("shift").led,
        Led::None,
        "Shift has no colour message (p.11)"
    );
    // p.8 DAW mode on/off.
    assert_eq!(
        led::init_messages("launch_control_3"),
        vec![vec![0x9f, 0x0c, 0x7f]]
    );
    assert_eq!(
        led::exit_messages("launch_control_3"),
        vec![vec![0x9f, 0x0c, 0x00]]
    );
    // p.12 RGB colour SysEx, device byte 16h; encoder LEDs by their
    // absolute-mode index.
    let mut out = Vec::new();
    led::encode(&q("btn44").led, 0xff8000, 8, &mut out);
    led::encode(&q("enc21").led, 0x0000ff, 8, &mut out);
    assert_eq!(
        out,
        vec![
            vec![0xf0, 0, 0x20, 0x29, 2, 0x16, 1, 0x53, 44, 127, 64, 0, 0xf7],
            vec![0xf0, 0, 0x20, 0x29, 2, 0x16, 1, 0x53, 21, 0, 0, 127, 0xf7],
        ]
    );
    assert_eq!(l.controls.len(), 16 + 8 + 7);
    // User guide v1.1 p.54: "LC3 DAW (macOS) or MIDIOUT2 (LC3 1 MIDI) (Windows)".
    assert!(l.port_hints.iter().any(|h| "lc3 daw".contains(h)));
    assert!(
        l.port_hints
            .iter()
            .any(|h| "midiin2 (lc3 1 midi)".contains(h))
    );
    assert!(
        profiles::by_id("launch_control_xl3").is_some()
            && profiles::by_id("launch_control_3").is_some()
    );
}

/// Screen messages as both programmer's guides print them (LC3 v1.1 and
/// LCXL3 v1.0, p.13–14), and only changes sent after the first frame.
#[test]
fn the_screen_shows_the_clock_and_sends_only_changes() {
    use crate::display::{self, Screen};
    assert_eq!(display::device("launch_control_3"), Some(0x16));
    assert_eq!(display::device("launch_control_xl3"), Some(0x15));
    assert_eq!(display::device("apc40_mk2"), None);
    // Configure: F0 00 20 29 02 <dev> 04 <target> <config> F7, stationary
    // display 35h, arrangement 2 with both auto bits (60h) set.
    assert_eq!(
        display::configure(0x16, 0x35, display::CONFIG_THREE_LINES),
        vec![0xf0, 0, 0x20, 0x29, 2, 0x16, 4, 0x35, 0x62, 0xf7]
    );
    // Text: F0 00 20 29 02 <dev> 06 <target> <field> <text> F7, ASCII only.
    assert_eq!(
        display::set_text(0x16, 0x35, 1, "A·b"),
        vec![
            0xf0, 0, 0x20, 0x29, 2, 0x16, 6, 0x35, 1, b'A', b' ', b'b', 0xf7
        ]
    );

    let mut s = sc_types::ClockSnapshot::idle(0);
    s.bpm = 128.0;
    s.active_source = Some(sc_types::SourceKind::DjLink);
    s.status = sc_types::SyncStatus::Locked;
    s.bar_number = 11;
    s.beat_in_bar = 2;
    let lines = display::clock_lines(&s);
    assert_eq!(
        lines,
        ["SYNC CORE", "128.0 BPM DJ Link", "12.3 locked"].map(String::from)
    );

    let mut screen = Screen::default();
    let mut out = Vec::new();
    screen.update(0x16, &lines, &mut out);
    assert_eq!(out.len(), 1 + 3 + 1, "configure, three lines, bring up");
    assert_eq!(out[0][6], 4);
    assert_eq!(
        out[4],
        vec![0xf0, 0, 0x20, 0x29, 2, 0x16, 4, 0x35, 0x7f, 0xf7]
    );
    out.clear();
    screen.update(0x16, &lines, &mut out);
    assert!(out.is_empty(), "nothing changed, nothing sent");
    s.beat_in_bar = 3;
    screen.update(0x16, &display::clock_lines(&s), &mut out);
    assert_eq!(out.len(), 2, "one line and bring up");
    assert_eq!(out[0][8], 2, "the third field");
    screen.reset();
    out.clear();
    screen.update(0x16, &display::clock_lines(&s), &mut out);
    assert_eq!(out.len(), 5, "after a reconnect everything again");
}
