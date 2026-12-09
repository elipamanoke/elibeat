# Implementation status

Legend:
* ✅ **fully implemented** – implemented and covered by automated tests
* 🟡 **partially implemented** – works, with the stated limitation
* 🧪 **simulated only** – implemented and tested against simulators/synthetic data; not yet verified with the real device/product
* ❌ **not implemented**

"Hardware" column: whether it was verified against real equipment in this
project. Nothing has been: the development environment had no audio interface,
no DJ players and no lighting/video software. **A real-equipment test pass is
the most important open item** (see ROADMAP).

## A – Audio analysis

| Feature | Status | Notes / evidence | Hardware |
|---|---|---|---|
| Live input via cpal (ASIO, WASAPI incl. loopback, CoreAudio, ALSA, JACK) | 🟡 | implemented; ASIO/JACK behind features; only the ALSA null device was available for testing | no |
| WAV file input (paced like a sound card) | ✅ | `sc-audio-io` tests | – |
| Lock-free audio transfer, no alloc/lock in the callback | ✅ | rtrb SPSC; callback only copies + stamps | – |
| Sample-clock → monotonic time mapping, drift measurement | ✅ | 120 µs worst error under jitter (test) | – |
| Onset detection (multiband SuperFlux) | ✅ | accuracy suite | – |
| BPM detection 90–180 BPM | ✅ | BPM error ≤ 0.04 on constant tracks | – |
| Beat phase tracking | ✅ | beat F 1.000, mean phase 0.2–1.3 ms (4/4 styles) | – |
| Downbeat / bar detection | ✅ | F 1.000 on 4/4 styles, 0.92 on DnB | – |
| Beat / bar / 1/8 / 1/16 phases | ✅ | ClockSnapshot | – |
| Kick / snare / hi-hat classification | 🟡 | kick F 0.24–0.80: fast-attack sub-bass is confused with kicks; used only for display/onset triggers, not for timing | – |
| Break / drop / silence detection | ✅ | break 1–1.5 bars after kick stops (by design), drop within 1 beat | – |
| Half/double-time handling | ✅ | one-octave range + manual ½×/2× | – |
| Tempo changes (ramps, jumps) | ✅ | ramp BPM err 0.48, jump p95 phase 48.7 ms during the transition | – |
| Smoothing, confidence | ✅ | hysteresis + confidence per estimate | – |
| Manual correction (BPM, beat, downbeat, nudge, reset) | ✅ | commands + analyzer API | – |
| Non-4/4 metres, auto metre detection | ❌ | beats_per_bar configurable, no detection | – |
| Real-music evaluation corpus | ❌ | suite is synthetic; `sync-core analyze --truth` is ready for annotated recordings | – |

## B – Pioneer Pro DJ Link

| Feature | Status | Notes | Hardware |
|---|---|---|---|
| Passive reception (keep-alive, beat, CDJ status) | 🧪 | parser tests + UDP loopback with simulator | no |
| Multiple players, master selection (status flag / longest-running / fixed) | 🧪 | state tests | no |
| Packet loss / player loss handling | 🧪 | timeouts, failover | no |
| Opt-in announce as virtual player | 🟡 | sends keep-alives; reception of status depends on players, untested | no |
| Interface selection | 🟡 | bind address + subnet filter; no per-NIC multicast config needed (broadcast) | no |
| Track metadata (rekordbox database), beat grids, waveforms | ❌ | not needed for timing | – |

## C – ShowKontrol

| Feature | Status | Notes | Hardware |
|---|---|---|---|
| TCNet passive node, layer state → observations | 🧪 | mapping unit-tested; live node via `tcnet` crate (feature) compiles, not run against ShowKontrol | no |
| Beat-line reconstruction from beat counter | 🧪 | 5.4 ms mean / 10.6 ms max in simulation | no |
| ShowKontrol timecode (LTC/MTC/Art-Net TC) | 🟡 | MTC decoding only (display), not a tempo source | no |

## D – Sync engine / master clock

| Feature | Status | Notes |
|---|---|---|
| Source priorities, Auto/Priority/Fixed modes | ✅ | `sc-sync` tests |
| Automatic failover without beat jumps | ✅ | unit test + end-to-end audio ↔ DJ Link test |
| Clock recovery, free-wheel with confidence decay | ✅ | `sc-clock` tests |
| Drift compensation (phase slewing, tempo slewing) | ✅ | |
| Prediction (next beat/bar times, look-ahead scheduling) | ✅ | |
| Clock fields: BPM, beat, bar, phases, 1/4 1/8 1/16, confidence, source, status | ✅ | ClockSnapshot |
| MIDI clock input (24 PPQN, Start/Continue/Stop/SPP) | 🧪 | decoder tests with 1 ms jitter; midir input not tested with a device |
| MTC input | 🟡 | decoded and displayed; not a tempo source by nature |
| Tap tempo | ✅ | least-squares over taps |

## E/F – Light and video outputs

| Feature | Status | Notes | Hardware |
|---|---|---|---|
| OSC over UDP, scheduled, latency-compensated | ✅ | loopback timing test (median 59 µs) | – |
| MIDI notes / CC / program / raw | 🟡 | encoding tested; midir port I/O untested (no MIDI in container) | no |
| MIDI clock output (24 PPQN, SPP, Start/Continue/Stop) | ✅ | generator tests (pulse timing < 1 µs vs. model) | no |
| Art-Net ArtDmx | ✅ | byte-layout test; not tested against a node | no |
| sACN E1.31 | ✅ | byte-layout test; not tested against a receiver | no |
| DMX beat channels, OSC state stream | ✅ | | – |
| Resolume preset | 🧪 | addresses documented – verify range (see INTEGRATIONS) | no |
| MagicQ preset | 🧪 | documented addresses | no |
| ONYX preset | 🟡 | user-mapped MIDI notes (no documented OSC beat API) | no |
| MadMapper preset | 🟡 | user-mapped generic OSC | no |
| Art-Net timecode / LTC output | ❌ | | – |

## G – Trigger engine

| Feature | Status |
|---|---|
| Grid triggers (N beats/bars, downbeat, beat-in-bar, subdivisions) predicted ahead | ✅ |
| Event triggers (drop, break, silence, tempo, BPM thresholds, player/track/master/source changes, onsets) | ✅ |
| Quantisation with grace window, lead/delay offsets | ✅ |
| Dedupe across clock corrections, exclusive-group priorities, cooldowns | ✅ |
| Firing log, test-fire | ✅ |
| Latency compensation per output | ✅ |

## H – User interface

| Feature | Status | Notes |
|---|---|---|
| Desktop app (Tauri 2, React 19), dark live UI | ✅ | built and run under Linux/X11 in CI-like conditions with the real engine; Windows/macOS builds not yet produced |
| Big BPM, bar.beat.16th, beat lights, phase bars | ✅ | |
| Waveform, spectrum, band onset meters | ✅ | |
| Devices, sources, DJ Link players, outputs (arming), triggers, settings, log, metrics | ✅ | |
| Visual trigger-rule editor | 🟡 | toggle/test + JSON editor; no form-based condition/action builder yet |
| Global hotkeys, MIDI-controller mapping for the UI | ❌ | in-window keys only (Space/B/D) |

## Reliability

| Feature | Status |
|---|---|
| Outputs disarmed at start; disarm = MIDI stop/all-notes-off, DMX zero | ✅ |
| Output reconnect (UDP/MIDI open retry every 2 s) | ✅ |
| Audio stall detection + device reopen | 🟡 | implemented; only exercised with file sources |
| Core-loop watchdog metrics (lateness, overruns, work time) | ✅ |
| Logging (UI log + tracing) | ✅ |
| Config validation, atomic save | ✅ |
| Crash-restart supervisor process | ❌ |
| Long soak test (hours) | ❌ | the end-to-end test runs 13 s |
