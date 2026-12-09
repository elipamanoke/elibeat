//! # sc-adapters – presets for lighting and video targets
//!
//! A preset is a starting configuration: one or more outputs plus trigger
//! rules. **Only interfaces that are documented by the vendor are used**, and
//! every address carries a [`Verification`] state and its source. Rules that
//! change the show (cue GO, clip launch) are shipped **disabled**; only
//! passive tempo/beat sync is enabled by default.
//!
//! Where a target has no documented beat/tempo interface we do not invent
//! one: the preset sends SYNC CORE's own generic OSC/MIDI signals which the
//! user maps with the target's learn function. See `docs/INTEGRATIONS.md`.

use sc_events::{Action, ArgValue, Condition, Quantize, TriggerRule};
use sc_output::{OutputConfig, OutputKind};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// Address/format documented by the vendor (manual, official docs).
    Documented,
    /// Address pattern from vendor docs, value range/semantics must be confirmed on the target version.
    DocumentedVerifyRange,
    /// Generic SYNC CORE signal, the user maps it with the target's learn function.
    UserMapped,
}

#[derive(Debug, Clone, Serialize)]
pub struct AddressDoc {
    pub address: String,
    pub meaning: String,
    pub verification: Verification,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub target: String,
    pub outputs: Vec<OutputConfig>,
    pub rules: Vec<TriggerRule>,
    pub addresses: Vec<AddressDoc>,
    pub setup_notes: Vec<String>,
}

fn rule(
    id: &str,
    name: &str,
    enabled: bool,
    condition: Condition,
    actions: Vec<Action>,
) -> TriggerRule {
    TriggerRule {
        id: id.into(),
        name: name.into(),
        enabled,
        condition,
        actions,
        priority: 0,
        exclusive_group: None,
        quantize: Quantize::Off,
        grace_ms: 0.0,
        offset_ms: 0.0,
        cooldown_ms: 0.0,
    }
}

fn osc(output: &str, address: &str, args: Vec<ArgValue>) -> Action {
    Action::Osc {
        output: output.into(),
        address: address.into(),
        args,
    }
}

fn osc_out(id: &str, name: &str, host: &str, port: u16) -> OutputConfig {
    OutputConfig {
        id: id.into(),
        name: name.into(),
        enabled: true,
        latency_ms: 0.0,
        zero_on_disarm: true,
        kind: OutputKind::Osc {
            host: host.into(),
            port,
        },
    }
}

const RESOLUME_SRC: &str = "Resolume Arena manual, 'OSC' chapter (resolume.com/support/en/osc); addresses visible in Arena via Shortcuts → Edit OSC";

/// Resolume Arena 7: OSC input (Preferences → OSC, default input port 7000).
pub fn resolume(host: &str, port: u16) -> Preset {
    let o = "resolume";
    Preset {
        id: "resolume".into(),
        name: "Resolume Arena".into(),
        target: "Resolume Arena 7".into(),
        outputs: vec![osc_out(o, "Resolume Arena", host, port)],
        rules: vec![
            rule("res_tempo", "Tempo → Resolume BPM", true, Condition::EveryNBeats { n: 1, offset: 0 }, vec![osc(o, "/composition/tempocontroller/tempo", vec![ArgValue::BpmNormalized { min: 20.0, max: 500.0 }])]),
            rule("res_resync", "Resync on every bar", true, Condition::Downbeat, vec![osc(o, "/composition/tempocontroller/resync", vec![ArgValue::Int(1)])]),
            {
                let mut r = rule("res_drop_col", "Drop → connect column 1", false, Condition::Drop, vec![osc(o, "/composition/columns/1/connect", vec![ArgValue::Int(1)])]);
                r.quantize = Quantize::Bar;
                r.grace_ms = 100.0;
                r
            },
        ],
        addresses: vec![
            AddressDoc { address: "/composition/tempocontroller/tempo".into(), meaning: "Composition BPM. Float parameter, normalised 0…1 over the 20–500 BPM range.".into(), verification: Verification::DocumentedVerifyRange, source: RESOLUME_SRC.into() },
            AddressDoc { address: "/composition/tempocontroller/resync".into(), meaning: "Resync button: restart the beat at 1.".into(), verification: Verification::DocumentedVerifyRange, source: RESOLUME_SRC.into() },
            AddressDoc { address: "/composition/columns/{n}/connect".into(), meaning: "Trigger column n.".into(), verification: Verification::Documented, source: RESOLUME_SRC.into() },
            AddressDoc { address: "/composition/layers/{l}/clips/{c}/connect".into(), meaning: "Trigger clip c on layer l.".into(), verification: Verification::Documented, source: RESOLUME_SRC.into() },
        ],
        setup_notes: vec![
            "Arena → Preferences → OSC: enable OSC Input, note the port (default 7000).".into(),
            "Confirm the tempo range on your version: right-click the BPM field → Edit OSC shows the address; send a known value and compare.".into(),
            "Alternative without OSC: SYNC CORE MIDI clock → Arena Preferences → MIDI, 'Sync to MIDI clock'.".into(),
        ],
    }
}

const MAGICQ_SRC: &str = "ChamSys MagicQ manual, 'OSC' section of the Remote Control chapter (secure.chamsys.co.uk/help/documentation/magicq/osc.html)";

/// ChamSys MagicQ: OSC over UDP (Setup → View Settings → Network, OSC rx port).
pub fn magicq(host: &str, port: u16) -> Preset {
    let o = "magicq";
    Preset {
        id: "magicq".into(),
        name: "ChamSys MagicQ".into(),
        target: "ChamSys MagicQ (PC/Mac/Linux and consoles)".into(),
        outputs: vec![osc_out(o, "MagicQ", host, port)],
        rules: vec![
            rule("mq_pb1_go_bar", "Every 4 bars → PB1 GO", false, Condition::EveryNBars { n: 4, offset: 0 }, vec![osc(o, "/pb/1/go", vec![])]),
            {
                let mut r = rule("mq_drop_pb2", "Drop → PB2 GO", false, Condition::Drop, vec![osc(o, "/pb/2/go", vec![])]);
                r.quantize = Quantize::Beat;
                r.grace_ms = 80.0;
                r
            },
            rule("mq_break_pb3", "Break → PB3 GO", false, Condition::Break, vec![osc(o, "/pb/3/go", vec![])]),
        ],
        addresses: vec![
            AddressDoc { address: "/pb/{n}/go".into(), meaning: "GO on playback n.".into(), verification: Verification::Documented, source: MAGICQ_SRC.into() },
            AddressDoc { address: "/pb/{n}/flash".into(), meaning: "Flash playback n (1 = on, 0 = off).".into(), verification: Verification::Documented, source: MAGICQ_SRC.into() },
            AddressDoc { address: "/pb/{n}".into(), meaning: "Playback n fader level.".into(), verification: Verification::DocumentedVerifyRange, source: MAGICQ_SRC.into() },
        ],
        setup_notes: vec![
            "MagicQ → Setup → View Settings → Network: set the OSC mode to receive and choose the receive port. MagicQ only accepts OSC over UDP.".into(),
            "MagicQ PC without hardware: remote control is limited (only some playbacks can be controlled); see the manual.".into(),
            "For tempo-based chases use MagicQ's own sound-to-light or MIDI inputs; mapping a SYNC CORE MIDI note per beat to a tap/BPM function is verified per show file.".into(),
        ],
    }
}

/// Obsidian ONYX: no publicly documented OSC beat/tempo address was found.
/// The preset uses MIDI notes (ONYX MIDI mapping / learn) and optionally
/// DMX beat channels via Art-Net/sACN.
pub fn onyx(midi_port: &str) -> Preset {
    let o = "onyx_midi";
    Preset {
        id: "onyx".into(),
        name: "Obsidian ONYX".into(),
        target: "Obsidian Control Systems ONYX".into(),
        outputs: vec![OutputConfig { id: o.into(), name: "ONYX MIDI".into(), enabled: true, latency_ms: 0.0, zero_on_disarm: true, kind: OutputKind::Midi { port: midi_port.into(), virtual_port: false } }],
        rules: vec![
            rule("onyx_beat", "Beat → note 60 (map to tap/BPM)", true, Condition::EveryNBeats { n: 1, offset: 0 }, vec![Action::MidiNote { output: o.into(), channel: 1, note: 60, velocity: 127, length_ms: 40.0 }]),
            rule("onyx_bar", "Downbeat → note 61", true, Condition::Downbeat, vec![Action::MidiNote { output: o.into(), channel: 1, note: 61, velocity: 127, length_ms: 40.0 }]),
            rule("onyx_drop", "Drop → note 62", false, Condition::Drop, vec![Action::MidiNote { output: o.into(), channel: 1, note: 62, velocity: 127, length_ms: 40.0 }]),
            rule("onyx_break", "Break → note 63", false, Condition::Break, vec![Action::MidiNote { output: o.into(), channel: 1, note: 63, velocity: 127, length_ms: 40.0 }]),
        ],
        addresses: vec![AddressDoc {
            address: "MIDI ch1 notes 60–63".into(),
            meaning: "Generic beat/bar/drop/break notes; assign to ONYX functions with MIDI learn.".into(),
            verification: Verification::UserMapped,
            source: "Obsidian ONYX manual, MIDI remote control / MIDI learn".into(),
        }],
        setup_notes: vec![
            "On Windows create a loopMIDI port and select it as output; ONYX listens to it as a MIDI input.".into(),
            "In ONYX map notes 60/61 to the BPM tap of the desired FX/chase group with MIDI learn.".into(),
            "Alternative: DMX beat channels (Art-Net/sACN) patched as a utility fixture.".into(),
        ],
    }
}

/// MadMapper: OSC input (Preferences → OSC, default port 8000). MadMapper
/// exposes its parameters via OSC/OSCQuery; the exact address of a parameter
/// is shown by MadMapper itself (right-click → copy OSC address), so the preset
/// sends SYNC CORE's generic signals for OSC learn.
pub fn madmapper(host: &str, port: u16) -> Preset {
    let o = "madmapper";
    let p = "/sync-core";
    Preset {
        id: "madmapper".into(),
        name: "MadMapper".into(),
        target: "MadMapper 5".into(),
        outputs: vec![osc_out(o, "MadMapper", host, port)],
        rules: vec![
            rule(
                "mm_beat",
                "Beat pulse",
                true,
                Condition::EveryNBeats { n: 1, offset: 0 },
                vec![osc(o, &format!("{p}/beat"), vec![ArgValue::Float(1.0)])],
            ),
            rule(
                "mm_bar",
                "Bar pulse",
                true,
                Condition::Downbeat,
                vec![osc(o, &format!("{p}/bar"), vec![ArgValue::Float(1.0)])],
            ),
            rule(
                "mm_bpm",
                "BPM",
                true,
                Condition::Downbeat,
                vec![osc(o, &format!("{p}/bpm"), vec![ArgValue::Bpm])],
            ),
            rule(
                "mm_drop",
                "Drop",
                false,
                Condition::Drop,
                vec![osc(o, &format!("{p}/drop"), vec![ArgValue::Float(1.0)])],
            ),
        ],
        addresses: vec![AddressDoc {
            address: format!("{p}/beat, {p}/bar, {p}/bpm, {p}/drop"),
            meaning: "Generic SYNC CORE signals; assign them in MadMapper with OSC learn.".into(),
            verification: Verification::UserMapped,
            source:
                "MadMapper documentation, 'OSC' (docs.madmapper.com); default OSC input port 8000"
                    .into(),
        }],
        setup_notes: vec![
            "MadMapper → Preferences → OSC: enable OSC input, port 8000 by default.".into(),
            "Use OSC learn on the target parameter, then send a test beat from SYNC CORE.".into(),
        ],
    }
}

pub fn all_defaults() -> Vec<Preset> {
    vec![
        resolume("127.0.0.1", 7000),
        madmapper("127.0.0.1", 8000),
        magicq("127.0.0.1", 8000),
        onyx("loopMIDI"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_are_consistent() {
        for p in all_defaults() {
            let ids: Vec<_> = p.outputs.iter().map(|o| o.id.clone()).collect();
            for r in &p.rules {
                for a in &r.actions {
                    assert!(
                        ids.iter().any(|i| i == a.output()),
                        "{}: rule {} targets unknown output",
                        p.id,
                        r.id
                    );
                }
                // Show-changing actions ship disabled.
                if matches!(r.condition, Condition::Drop | Condition::Break) || r.id.contains("go")
                {
                    assert!(!r.enabled, "{}: {} must ship disabled", p.id, r.id);
                }
            }
            assert!(!p.addresses.is_empty());
            serde_json::to_string(&p).unwrap();
        }
    }
}
