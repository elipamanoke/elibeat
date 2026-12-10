# Roadmap, risks and next steps

## Phases

| Phase | Content | State |
|---|---|---|
| 1 | Architecture, workspace, shared types, time base | done |
| 2 | Audio engine: input, lock-free transfer, sample clock; DSP: onsets, tempo, beat, downbeat, sections; synthetic test suite | done |
| 3 | Master clock + source arbitration, failover | done |
| 4 | Pro DJ Link (passive + opt-in announce), simulator | done (simulated) |
| 5 | Outputs OSC/MIDI/Art-Net/sACN with scheduling and arming | done |
| 6 | Trigger engine, generators, target presets | done |
| 7 | ShowKontrol/TCNet, MIDI clock/MTC input, engine runtime, CLI | done (TCNet simulated) |
| 8 | Desktop UI (Tauri + React) | done (Linux build verified) |
| 8b | Track-aware show control (BLT feature set): dbserver metadata, rekordbox import, show engine, Players/Show UI | done (simulated) |
| 9 | Field validation with real equipment, packaging, soak tests | **open** (installers via CI done) |

## Next steps (priority order)

The stage show (stage model, cues, Resolume Lumiverse, desktop panel) keeps
its own working list in [TODO.md](TODO.md).

1. **Real-equipment test pass** (Phase 9). Checklist:
   * audio: ASIO/WASAPI/CoreAudio interface at 128/256 frames; record a 1-h DJ
     set, annotate beats (or use rekordbox grids exported to text), score with
     `sync-core analyze --truth`;
   * CDJ-3000/XDJ network: passive beat timing vs. audio, master hand-over,
     cable pull; enable `announce` and confirm status packets;
   * CDJ-3000 + announce mode: `sync-core db-query <ip> <id>` for metadata,
     grid, cues and **phrases** (the analysis-tag request is unverified);
     import a real USB stick (`sync-core rekordbox inspect <root>`) and compare
     the ANLZ results with rekordbox;
   * ShowKontrol + Bridge: `--features tcnet`, compare to DJ Link on the same decks;
   * each target: verify the preset addresses with the product's OSC/MIDI
     monitor, measure end-to-end light/video latency with a camera at 240 fps
     and enter it as the output's `latency_ms`.
2. Kick/sub-bass classification (STATUS 🟡): a dedicated transient detector on
   the low band (envelope slope + spectral centroid of the attack).
3. Form-based trigger editor in the UI; MIDI-controller mapping for tap/arm.
4. ~~Windows/macOS installers~~ done via GitHub Actions (`release.yml`, unsigned); open: code signing (Apple Developer account, Windows certificate), ASIO build with SDK licence.
5. Art-Net timecode / LTC output; MTC as position source for timecode shows.
6. Soak test harness (hours, CPU-stress, network loss injection) in CI.
7. Supervisor process that restarts the engine and restores arming state
   only after an explicit confirmation.

## Risks

| Risk | Impact | Mitigation in place | Remaining |
|---|---|---|---|
| Pro DJ Link is reverse-engineered, firmware may change | DJ Link source fails | passive mode uses only the stable beat packet; fields marked V/U; audio failover | verify per firmware |
| TCNet has no beat timestamp | ±5–10 ms beat jitter from ShowKontrol | envelope fit, master clock slewing | real-world measurement |
| Audio analysis on non-4/4, beatless or live-band material | wrong tempo/phase | confidence + failover, manual BPM/beat/downbeat, half/double | metre detection not implemented |
| Kick classification errors | false kick onsets | not used for timing | improve classifier |
| Vendor OSC ranges differ by version (e.g. Resolume tempo) | wrong BPM at target | "verify range" marking, test_rule, MIDI-clock alternative | user verification |
| OS scheduling jitter (Windows timer resolution, power saving) | late outputs | precise sleep with 1 ms spin, look-ahead scheduling, timing stats | measure on target machine; disable CPU power saving |
| dbserver / ANLZ layouts are reverse-engineered; analysis-tag arguments unverified | missing phrases or metadata | library import as second source, errors shown per player, retries with backoff | verify on CDJ-3000 / CDJ-2000NXS2 |
| Joining the network (announce) to get status and metadata | player-number collisions | free number 1–4 chosen, opt-in, default off | verify with 4 real players |
| Network congestion on the show network | late/lost DJ Link or OSC packets | separate VLAN/switch recommended; late-drop counters | – |
| WebView unavailable/slow | UI issue only | engine independent of UI; CLI fallback | – |
| Accidental sends to a live show | show disruption | outputs start disarmed, disarm-all button, show-changing preset rules ship disabled | – |
