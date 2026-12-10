# Interfaces

All JSON follows the Rust types (serde). Field names are `snake_case`; enums
are tagged as documented. `schema` is 1.

## 1. Configuration (`EngineConfig`)

Generate a complete example with `sync-core config -p resolume -p magicq`.
See also [`examples/show.example.json`](../examples/show.example.json).

```jsonc
{
  "schema": 1,
  "audio": { "mode": "device", "host": "ASIO", "device": "Focusrite", "sample_rate": 48000, "buffer_frames": 128, "channels": [0, 1] },
  //       { "mode": "file", "path": "set.wav", "looped": true }
  //       { "mode": "test_signal", "style": "techno", "bpm": 128 }   styles: techno house trance drum_and_bass breakbeat half_time
  //       { "mode": "off" }
  "analyzer": { "bpm_min": 90, "bpm_max": 180, "...": "see sc-dsp/src/config.rs" },
  "audio_latency_ms": 0,
  "sync": {
    "mode": { "mode": "priority" },              // {"mode":"auto"} | {"mode":"fixed","source":"dj_link"}
    "priority": ["dj_link", "show_kontrol", "audio", "midi_clock", "mtc", "manual"],
    "sources": { "audio": { "enabled": true, "timeout_ms": 1500, "min_confidence": 0.3, "offset_ms": 0, "require_playing": true } },
    "switch_dwell_ms": 1000,
    "clock": { "max_slew": 0.04, "correction_beats": 2, "snap_threshold_beats": 0.3, "tempo_jump_ratio": 0.08, "tempo_slew_bpm_per_s": 8, "freewheel_after_ms": 1500, "confidence_half_life_ms": 8000, "beats_per_bar": 4 }
  },
  "djlink": { "enabled": true, "bind": "0.0.0.0", "accept_subnet": "169.254.0.0/16", "master": { "mode": "auto" }, "latency_ms": 1.0, "announce": false },
  "showkontrol": { "enabled": false, "latency_ms": 2.0, "prefer_master_layer": false, "fixed_layer": null },
  "midi_in": { "enabled": false, "port": "IAC", "latency_ms": 0, "beats_per_bar": 4 },
  "outputs": [
    { "id": "res", "name": "Resolume", "latency_ms": 0, "kind": { "type": "osc", "host": "10.0.0.5", "port": 7000 } },
    { "id": "mq",  "name": "MagicQ MIDI", "kind": { "type": "midi", "port": "loopMIDI", "virtual_port": false } },
    { "id": "an",  "name": "Art-Net", "kind": { "type": "art_net", "host": "2.255.255.255", "universe": 0 } },
    { "id": "sa",  "name": "sACN", "kind": { "type": "sacn", "universe": 1, "unicast": null, "priority": 100 } }
  ],
  "rules": [ /* see §2 */ ],
  "generators": { "midi_clock_output": "mq", "midi_clock_transport": true, "osc_state_output": "res", "osc_state_prefix": "/sync-core", "osc_state_rate_hz": 30, "dmx_beat_output": "an", "dmx_beat_channel": 1 },
  "trigger_lookahead_ms": 60,
  "core_period_us": 1000
}
```

Output fields: `enabled` (default true), `latency_ms` (receiver latency to
compensate; the message is sent that much earlier), `zero_on_disarm` (DMX).

## 2. Trigger rules (`TriggerRule`)

```jsonc
{
  "id": "drop_go", "name": "Drop → cue", "enabled": true,
  "condition": { "type": "drop" },
  "actions": [ { "type": "osc", "output": "mq", "address": "/pb/2/go", "args": [] } ],
  "priority": 0, "exclusive_group": null,
  "quantize": { "type": "bar" },   // off | beat | bar | {"type":"subdivision","per_beat":4}
  "grace_ms": 80,                  // event detected ≤ 80 ms after a grid point snaps back to it
  "offset_ms": -10,                // negative = lead (fire before the beat)
  "cooldown_ms": 0
}
```

Conditions (`type`): `every_n_beats {n, offset}`, `every_n_bars {n, offset}`,
`downbeat`, `beat_in_bar {beat (1-based)}`, `subdivision {per_beat}`, `drop`,
`break`, `silence_start`, `silence_end`, `tempo_change {min_delta_bpm}`,
`bpm_above {bpm, hysteresis}`, `bpm_below {bpm, hysteresis}`,
`source_changed`, `player_started {player?}`, `player_stopped {player?}`,
`track_changed {player?}`, `master_player_changed`,
`onset {kind: kick|snare|hi_hat|other, min_strength}`.

Actions (`type`): `osc {output, address, args[]}`,
`midi_note {output, channel 1–16, note, velocity, length_ms}`,
`midi_cc {output, channel, cc, value}`, `midi_program {output, channel, program}`,
`dmx {output, channel 1–512, value, release_ms?, release_value}`.

Argument values: `{"type":"int","value":1}`, `float`, `str`, `bool`,
`{"type":"bpm"}`, `{"type":"bpm_normalized","value":{"min":20,"max":500}}`,
`{"type":"beat_in_bar"}` (1-based), `beat_number`, `bar_number` (1-based),
`confidence`. For MIDI CC values floats 0–1 are scaled to 0–127; for DMX to 0–255.

## 3. Commands (UI / CLI / remote)

`Command` is adjacently tagged: `{"cmd": "...", "arg": ...}`. The CLI accepts
one JSON command per stdin line in `sync-core run`.

| cmd | arg | effect |
|---|---|---|
| `tap` | – | tap tempo (≥ 3 taps; least-squares) |
| `set_manual_bpm` | number \| null | manual tempo for clock and analyzer (null = automatic) |
| `beat_now` / `downbeat_now` | – | align beat / bar start to now |
| `release_downbeat` | – | return to automatic downbeat detection |
| `nudge_ms` | number | shift the phase |
| `halve_tempo` / `double_tempo` | – | octave correction of the analysis |
| `reset_analysis` | – | restart the analyzer state |
| `set_arbitration` | `{"mode":"priority"}` … | arbitration mode |
| `set_source_enabled` | `{"source":"audio","enabled":false}` | |
| `set_dj_link_master` | `{"mode":"auto"}` \| `{"mode":"player","player":2}` | |
| `arm` | `{"output":"res","armed":true}` | arm/disarm one output |
| `arm_all` | bool | |
| `set_rules` | `[TriggerRule]` | replace rules live |
| `test_rule` | rule id | fire a rule's actions now |
| `clock_stop` / `clock_resume` | – | |

## 4. Status (`EngineStatus`, ~30 Hz)

Top-level fields: `clock` (ClockSnapshot), `active_source`, `sources[]`
(health), `audio` (analysis state, spectrum, waveform, load, drift…),
`djlink` (players, master, ports, errors), `showkontrol`, `midi_in`
(incl. MTC timecode), `outputs[]` (armed, connected, sent, late drops, errors,
timing histogram), `recent_triggers[]`, `metrics` (core-loop timing, source
latency), `log_seq`. Types: `crates/sc-engine/src/status.rs`,
TypeScript mirror: `apps/desktop/src/types.ts`.

`ClockSnapshot`: `at_ns, bpm, beat_position, beat_number, bar_number,
beat_in_bar (0-based), beats_per_bar, beat_phase, bar_phase, is_downbeat,
quarter/eighth/sixteenth_position, next_beat_ns, next_bar_ns, confidence,
active_source, status (idle|acquiring|locked|freewheel|stopped),
phase_error_beats`.

## 5. Generated signals

**OSC state stream** (`/{prefix}` default `/sync-core`, 30 Hz):
`/bpm f`, `/beat i i i` (bar 1-based, beat-in-bar 1-based, beat number),
`/phase f f` (beat phase, bar phase), `/confidence f`, `/status s`.

**DMX beat channels** (5 consecutive channels from `dmx_beat_channel`, 44 Hz):

| Offset | Content |
|---|---|
| +0 | BPM − 50 (clamped 0–255; 128 BPM → 78) |
| +1 | beat phase ramp 255 → 0 |
| +2 | bar phase ramp 255 → 0 |
| +3 | beat in bar (1…4) |
| +4 | beat pulse: 255 for 60 ms at each beat, else 0 |

**MIDI clock**: 24 pulses per quarter note predicted from the master clock;
on start Song Position Pointer (relative to the current bar) + `Start` (bar
start) or `Continue`; `Stop` when the clock stops.

## 6. Wire formats implemented

| Protocol | Reference | Implementation |
|---|---|---|
| OSC 1.0 over UDP | opensoundcontrol.org spec 1.0 | `rosc` encoder |
| MIDI 1.0 (notes, CC, PC, clock F8, start FA, continue FB, stop FC, SPP F2, MTC F1 / full-frame SysEx) | MIDI 1.0 Detailed Specification | `sc-output/src/message.rs`, `sc-engine/src/midi_in.rs` |
| Art-Net 4 ArtDmx (OpCode 0x5000, ProtVer 14) | Art-Net 4 specification (Artistic Licence) | `sc-output/src/artnet.rs` (byte-layout test) |
| ANSI E1.31-2018 (sACN) data packet | ANSI E1.31 | `sc-output/src/sacn.rs` (byte-layout test) |
| Pro DJ Link (keep-alive 0x06, beat 0x28, CDJ status 0x0a) | see INTEGRATIONS.md | `sc-djlink/src/packets.rs` with per-field verification table |
| TCNet | TC Supply TCNet Link Specification | via `tcnet` crate |
| Pro DJ Link dbserver (TCP 12523 port query, message/field encoding, menus, beat grid, cues, waveform preview, analysis tag) | community documentation, see INTEGRATIONS.md | `sc-djlink/src/dbserver.rs` (+ `dbserver_mock.rs`) |
| rekordbox ANLZ `.DAT/.EXT` (PMAI, PQTZ, PCOB, PCO2, PWAV, PSSI) | community documentation | `sc-rekordbox/src/anlz.rs` (parser + builder for tests) |
| rekordbox `export.pdb` | via `rekordbox-pdb` crate | `sc-rekordbox/src/lib.rs` |

## 7. Show (`EngineConfig.show`)

```jsonc
{
  "cues": [{
    "id": "cue_drop", "name": "Drop", "enabled": true,
    "track": "artist|title|420",          // signature: artist|title|duration_s, lowercased
    "start_beat": 257, "end_beat": 385,   // track beats from 1, end exclusive
    "filter": { "type": "on_air" },       // any | master | on_air | {type:player, player:n}
    "entered": [], "started": [ /* Action */ ], "beat": [], "ended": [], "exited": []
  }],
  "phrase_triggers": [{
    "id": "chorus", "name": "Chorus", "enabled": true,
    "kinds": ["chorus"],                  // prefix match: "verse" matches verse1..6; [] = all
    "filter": { "type": "master" }, "track": { "type": "any" },
    "started": [], "beat": [], "fill": [], "ended": []
  }],
  "track_triggers": [{
    "id": "t1", "name": "Any track", "enabled": true, "filter": { "type": "on_air" },
    "track": { "type": "title_contains", "value": "remix" },
    "loaded": [], "started": [], "stopped": [], "unloaded": []
  }]
}
```

Actions are the trigger-rule actions (section 2). Additional OSC/DMX argument
templates for show actions: `player_number`, `track_title`, `track_artist`,
`track_beat`, `player_bpm`, `phrase_kind`, `cue_name`.
`library_path` (JSON, default `library.json` next to the config) stores
imported tracks; `metadata.enabled` / `metadata.query_port` control the
dbserver client. Desktop commands: `track(player)`, `import_library(path)`,
`library_search(query)`, `library_track(signature)`, `save_show(show)`.
`EngineStatus.players[]` and `EngineStatus.show` carry per-player track state
and recent show firings.

## 8. Step sequencers (`EngineConfig.sequencers`)

```json
{ "id": "seq1", "name": "Strobe & Layers", "steps_per_beat": 4, "chain": "loop", "auto_start": false,
  "lanes": [
    { "id": "kick", "name": "Strobe", "actions": [
        { "type": "dmx", "output": "dmx", "channel": 1, "value": { "type": "velocity" }, "release_ms": 40 } ] },
    { "id": "dim", "name": "Layer 2 opacity", "envelope": {
        "output": "resolume", "target": { "type": "osc", "address": "/composition/layers/2/video/opacity" },
        "min": 0, "max": 1, "attack": 0, "hold": 0.25, "release": 0.75, "unit": "beats",
        "curve": "exponential", "rate_hz": 60, "velocity": true } } ],
  "patterns": [
    { "id": "a", "name": "A", "length": 16, "repeats": 4, "steps": { "kick": [1,0,0,0, 1,0,0,0], "dim": [0,0,0.6] } } ] }
```

* `chain`: `loop` | `hold_last` | `stop`. Steps: 0 = off, otherwise velocity 0…1; missing steps are off.
* Envelope `target`: `osc` (float, min…max as given), `midi_cc` (min/max 0…1 → 0…127), `dmx` (→ 0…255).
* Commands: `{"cmd":"seq","arg":{"cmd":"start","id":"seq1","launch":"bar"}}`,
  `{"cmd":"stop","id":…}`, `{"cmd":"jump","id":…,"pattern":1,"launch":"pattern_end"|"bar"|"step"}`, `{"cmd":"stop_all"}`.
* Status: `EngineStatus.sequencers[] = { id, running, position: { pattern, pass, step } | null, queued }`.
* Tauri: `save_sequencers(sequencers)` applies live and persists.

## 9. Hardware controllers (`EngineConfig.controllers`)

```json
{ "id": "apcmini", "name": "APC mini mk2", "enabled": true, "profile": "apc_mini_mk2",
  "in_port": "APC mini mk2", "out_port": "", "lcxl_template": 8, "flip_grid": false,
  "learned": { "knob1": { "type": "cc", "channel": 8, "cc": 13 } },
  "bindings": [
    { "control": "pad56", "label": "Clip 1", "color": "#3fe0ff", "feedback": { "type": "press" },
      "commands": [ { "cmd": "seq_jump", "id": "seq1", "pattern": 0 } ],
      "press":   [ { "type": "osc", "output": "resolume", "address": "/composition/layers/1/clips/1/connect", "args": [ { "type": "int", "value": 1 } ] } ],
      "release": [],
      "values":  [] } ] }
```

- `profile`: `apc_mini_mk2`, `apc40_mk2`, `launchpad_x`, `launch_control_xl`, `generic`.
  Port names are matched as substrings; empty `out_port` = same name as `in_port`.
- `commands[].cmd`: `tap`, `beat_now`, `downbeat_now`, `halve_tempo`, `double_tempo`,
  `nudge_ms{ms}`, `arm_all`, `disarm_all`, `toggle_arm_all`, `clock_stop`, `clock_resume`,
  `test_rule{id}`, `seq_start{id}`, `seq_stop{id}`, `seq_toggle{id}`, `seq_jump{id,pattern}`, `seq_stop_all`.
- `press` / `release`: the same actions as trigger rules (section 2), sent immediately.
- `values[]`: `{output, target: {type:"osc",address} | {type:"midi_cc",channel,cc} | {type:"dmx",channel}, min, max}`;
  the control position (0…1) is scaled to min…max.
- `feedback.type`: `press`, `beat`, `downbeat`, `armed`, `seq_running{id}`, `seq_pattern{id,pattern}`.
- Commands: `controller_learn {controller, control|null}` (null = monitor only),
  `controller_cancel_learn`, `controller_identify {controller, control}`; Tauri
  `save_controllers`, `controller_profiles`.
- Status `controllers`: per controller `input_connected`, `output_connected`, `error`,
  `learning`; `recent` control events; `learned` (last learned input).

## 10. Ableton Link (`EngineConfig.link`)

```json
{ "enabled": false, "quantum": 4, "lead": true, "start_stop_sync": false, "lead_offset_ms": 0 }
```

- `quantum`: whole number 1…16 (beats per bar for phase alignment).
- `lead`: push master tempo/bar phase while the master is locked to a non-manual, non-Link source.
- Source kind `ableton_link` takes part in arbitration (default rank above `manual`);
  older configs get it inserted automatically.
- Command `SetLink(settings)` / Tauri `set_link {link}`: applied live, persisted.
- Status `link`: `available` (built with the `link` feature), `enabled`, `peers`, `tempo`,
  `phase` (0…quantum), `playing`, `leading`, `corrections`.

