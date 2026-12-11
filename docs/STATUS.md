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
| Full CDJ status (play state, master, on-air, pitch, loaded track, beat number) | 🧪 | needs announce mode; simulator + state tests | no |
| Track metadata, beat grid, cues, waveform preview from the players (dbserver, TCP 12523/1051) | 🧪 | client tested against an in-repo mock server built from the community protocol description | no |
| Song structure (phrases) live from the player | 🧪 | via the analysis-tag request; **argument layout unverified** (reference docs unreachable during development) – falls back to the imported library | no |
| Player control (sync on/off, master hand-off, fader start) | ❌ | deliberately not implemented: sending commands to players during a show is a risk the timing use case does not need | – |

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

## J – Stage model (slices, groups, patterns)

Spatial counterpart to the trigger engine: *where* on the stage something
happens. See [INTEGRATIONS.md § Resolume Advanced Output](INTEGRATIONS.md) for
the file format and why there is no API for it. Open work and known weak
points: [TODO.md](TODO.md).

| Feature | Status | Notes | Hardware |
|---|---|---|---|
| Advanced Output reader (screens, slices, canvas region, output rect, warp, output device) | ✅ | parsed from **real Arena 7.21.0 preset files** (`crates/sc-stage/tests/fixtures`), both the preset (`XmlState`) and live (`ScreenSetup`) root forms | file verified |
| Physical vs feed-only screens (Display vs Virtual/Syphon/NDI) | ✅ | | file verified |
| Stage map: slices as addressable elements with stage coordinates | ✅ | | – |
| Named groups via selectors (screen name, label, canvas region, ids, physical, any) | ✅ | membership re-resolves after a rebuilt rig, so nothing is re-assigned by hand | – |
| Auto groups on load (whole stage, one per screen, canvas thirds) | ✅ | a new rig is addressable without configuring anything | – |
| Step patterns in musical time (bars, beats, subdivisions) | ✅ | survive tempo changes and pitch fades | – |
| Pattern generators (sweep, pulse, alternate, mirror) | ✅ | built from a group's current members | – |
| Direction forward / backward / ping-pong, live speed multiplier, live delay | ✅ | | – |
| Per-element latency pre-compensation (lead time per slice) | ✅ | each element is evaluated at its own time: a slow output sees the next step early, a positive pattern delay makes the whole pattern late. **Fixed 2026-12-10:** the delay used to be added to the lead, so a positive delay fired *early*, against its own documentation | no |
| Room model (width/depth/height in metres, walls, xyz placement) | ✅ | right-handed, z upwards from the floor | – |
| Slice placement with lower and upper edge height | ✅ | canvas region stays separate: it says which pixels, not where it hangs | – |
| Lighting fixtures as stage elements (same patterns as slices) | ✅ | placed at xyz with universe/address/channels; one group can hold walls and lamps | no |
| Fixture lines (a row on a truss, evenly spaced, consecutively patched) | ✅ | rolls into the next universe rather than splitting a fixture | no |
| Room-aware orderings (across, depth, height, around a centre) | ✅ | falls back to canvas coordinates where nothing is placed yet | – |
| Cyclic groups (360° pillar, ring of lamps) | ✅ | ordered by angle; a sweep closes without a gap | – |
| Stage profiles for an event series (save and reload a setup) | ✅ | reattaches by id, then label, then screen name, because Resolume renumbers ids on every rebuild; lamps are owned by the profile; unmatched entries are reported, not dropped | – |
| Fixture import/export (MVR, which MagicQ and other visualisers read) | ❌ | the exchange format is settled, the importer is not written | – |
| Resolume DMX Lumiverse: reading fixtures, pixel blocks, start channels, output settings | ✅ | parsed from a **real preset** with a Lumiverse added by hand (Arena 7.29.0 rev 33052), shipped as a fixture | file verified |
| Lumiverse fixtures become stage elements with universe, address and channels | ✅ | channels past 512 roll into the next universe, as Arena does | – |
| Adding fixtures to a Lumiverse **Arena created** (the safe path) | ✅ | a slice id the file already has and a Lumiverse name two screens share are refused (tested since the 2026-12-10 review; before, the first was written and the second went into whichever came first). The result is the original file with the new `DmxSlice` blocks inserted and **not one byte changed anywhere else** (asserted); an independent XML parser confirms the file is well formed and that the only new elements are those slices; a generated slice has the **same 82-node structure and the same attribute names** as a slice Arena wrote, with only its id, name, start channel, canvas position and instance uuid differing | nothing is invented but the slice `uniqueId` and the fixture instance uuid. **Confirmed in Arena 7.29.0 (rev 33052), 2026-12-10:** the user's preset with two slices added at channels 97 and 145 imported without error and shows both fixtures at those addresses |
| Creating a whole Lumiverse from scratch | ⚠️ | structure proven: fed the ids from a hand-made Lumiverse, the generator reproduces that block **byte for byte** | needs an invented `OutputDeviceDmx` `idHash`, which Arena assigns at runtime and which is **not derivable** (ten observed values match no common hash of the device id; the three displays carry consecutive values). **Crashed Arena 7.29 twice.** Prefer adding to an existing Lumiverse. The `add_lumiverse` example used to fall back to this path when the Lumiverse name was left out; it now refuses and writes nothing, and runs it only with `--new-lumiverse` (tested by running the built example) |
| Fixture instance ids are valid RFC 4122 version 4 UUIDs | ✅ | checked against the three UUIDs in the user's own export; the generator forces the version and variant nibbles | the first generated files used 32 hex digits with an **invalid** version nibble, unlike anything Arena writes: the likeliest reason its render thread dereferenced a null fixture instance |
| Looks (per-slice content placement, StageFlow-style) | ❌ | needs the render side, i.e. the Resolume plugin | – |
| Stage tab in the desktop app (slice map, room plan, placement, groups, step grid, profiles) | 🟡 | built and checked in the browser simulation against the real club preset (screenshot review); not yet run in the Tauri shell with the engine | no |
| Live step indicator in the grid (driven by the engine clock) | ✅ | display only; nothing is sent | – |
| Looks: several patterns at once, each with level, colour and density | ✅ | highest level wins per element; a density rule thins only its own layer. **Fixed 2026-12-10:** it used to switch off any element another layer had lit at the same level, so a full pulse under a thinned accent went down to the accent's density | – |
| Cues with musical go: now, next beat, next bar, next phrase | ✅ | a press a hair before the boundary takes that boundary; the last press wins. Bars and phrases count from the clock's downbeat. **Fixed 2026-12-10:** they used to count from the clock's start and ignore its bar offset (DJ Link downbeat, "downbeat now"), so with any offset but 0 a next-bar cue, a phrase step and a bar pattern landed 1 to 3 beats off. After a clock restart at beat 0 (stopped clock given a tapped or typed tempo) a waiting cue takes the next grid point of the new count; it used to wait for its old beat position | – |
| Cues bound to the music (drop, break, silence) | ✅ | the analyser's own section events; nothing new is detected | file only |
| Cue list stepping on by itself every N bars (phrase-bound looks) | ✅ | an explicit call is never overruled by the phrase step; after a clock restart the list keeps stepping on the new count (it used to stand still until the old phrase came round again) | – |
| Energy value 0..1 from section state and kick density | 🧪 | **heuristic, not a measurement**: silence 0, break 0.3, groove 0.7, plus up to 0.3 for a kick on every beat, fast attack, slow release; a fader overrides it. When the clock jumps back the counted kicks move with it (a break after a restart used to sit at 0.6 instead of 0.3) | not judged on a real night yet |
| Energy-driven density (energy thins or fills a step, evenly across the rig, no flicker) | ✅ | the choice changes only when the count does | – |
| One frame rendered for lamps (DMX) and video slices (OSC) from the same stage model | ✅ | DMX: RGB orderings, RGBW, single-channel dimmer; an unknown colour format is skipped and reported, never guessed | – |
| Driving patterns from the clock into outputs | ✅ | `StageGenerator` in the engine core loop; a stopped clock holds the last frame instead of blacking out; slices go out on change plus a full refresh each second. Frames are computed and due one output latency ahead (the largest of the outputs the show sends to). **Fixed 2026-12-10:** they were due "now", so an output compensating more than 50 ms (the config allows 55 ms) dropped every frame as late, and smaller latencies were ignored. Switching the show off or replacing it sends every lamp to 0 and every slice to 0 first; before, the lamps stayed on the last frame | **end to end over real UDP**: synthetic 128 BPM audio, engine lock, a pulse cue on the club's four bars arrives as ArtDmx at about 40 packets/s (118 in 3 s) with one on/off change per beat (6 changes in 3 s against 6.4 beats), each change 2.6 to 26.2 ms after the clock's beat locally, the 40 Hz frame rate being the spread (the median is asserted within 30 ms; a CI macOS VM once delivered a single change 100.8 ms late). A 55 ms OSC output receives the slices with none dropped late. Switched off, every ArtDmx packet of the next 1.5 s carries 0 |
| One DMX packet per frame (`OutMsg::DmxRuns`) | ✅ | found by the end-to-end test: sent fixture by fixture, three of four packets showed the first bar on the new step and the last on the old one, at four times the packet rate | – |
| Video slice OSC address | 🟡 | **user-mapped template** (`/sync-core/slice/{index}/level` by default; `{index}` is the position among all video slices in file order, stable when others are left out, tested): Resolume has no OSC address for a single Advanced Output slice, so the receiver is a layer, a MadMapper surface or the coming plugin | no |
| Stage show controls in the desktop app (cue buttons, energy fader, live levels) | ❌ | the engine takes `stage_go` and `stage_energy` commands already; the panel is not built | – |
| Resolume plugin (per-slice masking and content placement, speed/delay as plugin parameters) | ❌ | native FFGL work, buildable and verifiable only against a real Arena install | – |

## I – Track-aware show control (Beat Link Trigger feature set, built in)

SYNC CORE covers the important Beat Link Trigger functions itself, so BLT does
not have to run alongside it.

| Beat Link Trigger function | SYNC CORE | Status | Notes |
|---|---|---|---|
| Player status window (track, BPM, pitch, beat, master, on-air) | Players tab | 🧪 | |
| Waveform + playhead + cue/phrase overview per player | Players tab | 🧪 | preview waveform (400 columns), no scrolling detail waveform |
| Track metadata from the players | `sc-djlink::dbserver` | 🧪 | |
| Metadata without querying players (archive / USB import) | `sc-rekordbox` import | 🟡 | `export.pdb` (real fixtures) + ANLZ `.DAT/.EXT` (synthetic test files only); Device Library Plus (`exportLibrary.db`) not supported |
| Show: cues bound to beat ranges of specific tracks | `sc-show` + Show tab | ✅ | entered / started / beat / ended / exited, player filter any / master / on-air / player n; end-to-end test with simulated player + mock dbserver |
| Phrase triggers (rekordbox phrase analysis) | `sc-show` | ✅ | started / beat / fill / ended per phrase kind; depends on phrase data being available (library or player) |
| Track triggers (loaded / started / stopped / unloaded) | `sc-show` | ✅ | match any / signature / title / artist / genre |
| Track matching across re-exports | signature artist + title + duration (±1 s) | ✅ | not rekordbox IDs, which change per export |
| Outputs: MIDI, OSC, DMX (Art-Net/sACN) | shared trigger actions | ✅ | templates: track_title, track_artist, track_beat, player_number, player_bpm, phrase_kind, cue_name |
| Expressions / scripting (Clojure in BLT) | – | ❌ | templated arguments and filters instead; no user code in the real-time path |
| Ableton Link | Ableton Link source + leader | ✅ / 🟡 | section L |
| Carabiner / MIDI clock out / tempo to lighting | existing generators | ✅ | MIDI clock, OSC tempo, DMX beat channels (section E/F) |
| Firing ahead of the beat (lookahead per cue) | – | ❌ | show events fire when the beat packet arrives (+ output latency compensation) |
| Player control (sync, master, fader start) | – | ❌ | deliberately not implemented |

## M – Step sequencer (`sc-seq`, Sequencer tab)

| Feature | Status | Notes |
|---|---|---|
| Sequencers with lanes × steps, locked to the master clock | ✅ | 1/2/3/4/6/8 steps per beat; several sequencers run in parallel ("layers"); steps are predicted in the look-ahead window and sent on the grid like grid rules (test: 125 ms grid at 120 BPM, every step exactly once) |
| Step velocity | ✅ | 0…1 per step; `velocity` argument for OSC/CC/DMX, MIDI note velocity scaled |
| Pattern chain with repeats per pattern | ✅ | after `repeats` passes the next pattern follows; after the last: loop / repeat last / stop |
| Start on next bar, jump to a pattern at pattern end / next bar / next step | ✅ | jump is shown as queued until it takes effect |
| Envelopes per lane (attack / hold / release, beats or ms, linear / exponential / smooth) | ✅ | rendered at 1…200 Hz as OSC float, MIDI CC or DMX channel; retrigger restarts; resting value sent exactly at the end of the release; only changed values are sent |
| Live editing | ✅ | saving keeps running sequencers at their chain position |
| Sequencer UI (grid, velocity, chain with pass counter, lane targets, envelope editor + preview) | 🧪 | verified in the browser simulation; not yet against a real Resolume/ONYX/MagicQ |
| Start/stop/jump from a MIDI controller | ✅ | via controller bindings (section K) |
| Last message sent per lane (address, output, taken or dropped, age; the lane flashes) | 🧪 | engine side verified end to end over real UDP: two lanes on one output, each lane's own address 14 times in 8 s on the wire and in the view (`sc-engine/tests/sequencer.rs`); UI verified in the browser simulation |
| Swing, probability, per-step parameter locks | ❌ | |

## K – Hardware controllers (`sc-control`, Controllers tab)

Hardware not yet tested on real devices: all bytes come from the vendors'
programmer documents (see INTEGRATIONS → "MIDI controllers").

| Feature | Status | Notes |
|---|---|---|
| Profiles: APC mini mk2, APC40 mkII, Launchpad X, Launch Control XL, Launch Control XL 3, Launch Control 3, generic | ✅ / 🟡 | Launch Control XL 3 and Launch Control 3 in DAW mode with RGB LEDs and the screen showing tempo, source, bar.beat and sync state (messages tested byte for byte against both programmer's guides; Launch Control 3 from its programmer's reference guide v1.1, not yet tried on the device; Page/Track/Function/Mode are learned, their numbers are not in the document); layouts and note/CC numbers from the vendor PDFs; APC40 clip-grid orientation is not documented (option *flip clip grid* + IDENTIFY); Launch Control XL factory template numbers are not in its document → every control is learned |
| MIDI learn, monitor, identify (light one control white for 1 s) | ✅ | learned inputs are stored per controller in the config |
| One control → several programs | ✅ | per binding: SYNC CORE commands + press/release actions to any outputs (OSC, MIDI, DMX) + value targets for faders/knobs/encoders |
| SYNC CORE commands | ✅ | tap, beat/downbeat now, ÷2/×2, nudge, arm/disarm/toggle, clock stop/resume, fire rule, sequencer start/stop/toggle/jump/stop-all |
| LED feedback (binding colour; pressed / beat / downbeat / armed / sequencer running / pattern playing, queued pattern blinks) | ✅ | Akai RGB palette (128 entries from the APC mini mk2 document, identical in the APC40 document), Launchpad X RGB SysEx, Launch Control XL red/green; only changed LEDs are sent, 30 Hz; blink locked to the beat phase |
| Hot-plug | ✅ | ports are retried every 2 s; LEDs are re-sent after reconnect |
| Controllers tab: drawing coloured by binding, binding editor, "button → functions" table filterable by program / 2+ programs | 🧪 | verified in the browser simulation |
| Encoders (APC40 tempo/cue relative) | ✅ | accumulated into 0…1 |
| Pages / banks, shift layer, MIDI thru to other software | ❌ | |
| Real-hardware test | ❌ | waiting for the devices |

## L – Ableton Link (`sc-engine/src/link.rs`, Sources tab)

Official Ableton Link SDK via `rusty_link` 0.4.9 (abl_link C wrapper). Because
of it SYNC CORE is licensed GPL-3.0-or-later (README → License).

| Feature | Status | Notes |
|---|---|---|
| Enable/disable live, peer count, session tempo and phase | ✅ | wording per the SDK's integration guidelines ("Ableton Link", "Enabled"/"Disabled") |
| **Lead**: session tempo + bar phase follow the master clock while it is locked to DJ Link / ShowKontrol / audio / MIDI clock / MTC | ✅ | tested against the real SDK (tempo exact, phase < 2 ms); phase re-aligned only above 1.5 ms error, at most every 250 ms; manual tempo never leads, so joining never overrides an existing session (test plan TEMPO-2/-5) |
| **Source**: session with peers → `ableton_link` observations in the arbitration | 🟡 | tempo folded by powers of two into 40…300 BPM (TEMPO-4); two-peer test needs IP multicast, which neither the build sandbox nor the GitHub runners provide → marked `#[ignore]` (approved by the user), run it on a real machine with `cargo test -p sc-engine -- --ignored follows_a_peer` |
| Start Stop Sync | 🟡 | leader sets "playing"; follower reports it; not tested with a peer |
| Lead offset (ms) | ✅ | shifts the session's beats against the master clock |
| Link test plan with LinkHut / Ableton Live | ❌ | to do on a real network |

## H – User interface

| Feature | Status | Notes |
|---|---|---|
| Desktop app (Tauri 2, React 19), dark live UI | ✅ | built and run under Linux/X11 with the real engine; Windows/macOS installers built by GitHub Actions (`release.yml`), unsigned, not yet run on a real Windows/Mac show machine. Output timing verified on Windows (CI VM, p95 79 µs); macOS wake-up precision verified on a real Apple Silicon Mac (worst 0.37 ms, `timing-probe`); the GitHub macOS VM cannot run threads on time, so its timing tests are informational (see TESTING.md) |
| Big BPM, bar.beat.16th, beat lights, phase bars | ✅ | |
| Waveform, spectrum, band onset meters | ✅ | |
| Devices, sources, DJ Link players, outputs (arming), triggers, settings, log, metrics | ✅ | |
| Players window (per player: track, waveform, phrases, cues, playhead, active show cues) | 🧪 | verified in the browser mock and against the CLI simulator; no real players |
| Stage tab (Advanced Output picker, slice map, room plan, placement, groups, patterns, profiles) | 🟡 | browser simulation only so far; see § J |
| Show editor (library import, track search, click-to-range cues, phrase/track triggers, JSON edit) | 🟡 | form builder for single OSC/MIDI/DMX actions; complex actions via JSON |
| Visual trigger-rule editor | 🟡 | toggle/test + JSON editor; no form-based condition/action builder yet |
| Message monitor (Monitor tab): everything SYNC CORE sends, with the rule or sequencer lane it came from and whether the output took it; OSC received on a chosen UDP port | 🧪 | engine side tested: paging, recording only while watched, OSC received on a port, a taken port refused with a reason, stopping frees it (`sc-engine/src/monitor.rs`), sent entries match the wire (`tests/sequencer.rs`); UI verified in the browser simulation. Sees only traffic to its own port: OSC between two other programs needs packet capture, not built |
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
