# SYNC CORE – Real-Time Audio & DJ Show Synchronization Engine

SYNC CORE builds one precise musical master clock from several timing
sources and drives lighting and video systems with it:

```
 Line-in / USB / ASIO audio ─┐                         ┌─ OSC   → Resolume Arena, MadMapper, ONYX, MagicQ
 Pioneer Pro DJ Link ────────┤   Source arbitration    ├─ MIDI  → notes, CC, 24-PPQN clock, Start/Stop/SPP
 ShowKontrol (TCNet) ────────┼─▶ + master clock      ─▶├─ Art-Net (ArtDmx)
 MIDI clock / MTC ───────────┤   + trigger engine      ├─ sACN (E1.31)
 Tap / manual ───────────────┘                         └─ UI (Tauri desktop app), CLI
```

**Kurzüberblick (DE):** Rust-Kern mit Echtzeit-Audioanalyse (Onsets, BPM, Beat-Phase, Downbeat, Break/Drop/Stille),
Pro-DJ-Link-, TCNet-, MIDI-Clock/MTC- und manuellen Quellen, sprungfreiem Failover zwischen Quellen, einer
vorausschauenden Trigger-Engine mit Quantisierung und Latenzkompensation sowie Ausgängen für OSC, MIDI, Art-Net und
sACN. Ausgänge starten immer **unscharf** (disarmed). Desktop-Oberfläche mit Tauri 2 + React. Jede Zahl in dieser
Dokumentation stammt aus einem Test im Repository – siehe [docs/TESTING.md](docs/TESTING.md). Der Umsetzungsstand jeder
Funktion steht in [docs/STATUS.md](docs/STATUS.md).

**Track-aware shows (Beat-Link-Trigger-Funktionen eingebaut):** Mit eingeschaltetem Announce-Modus liest SYNC CORE
Titel, Beatgrid, Cues, Wellenform und Phrasen direkt von den CDJs (dbserver) oder aus einem importierten rekordbox-USB-Export.
Show-Cues hängen an Beat-Bereichen bestimmter Tracks, Phrasen-Trigger an der rekordbox-Songstruktur (Intro/Up/Down/Chorus…),
Track-Trigger an Laden/Start/Stopp. Tabs **Players** und **Show** in der Desktop-App; Beat Link Trigger muss nicht parallel
laufen. Stand je Funktion: [docs/STATUS.md § I](docs/STATUS.md).

**Bühnenmodell (Slices, Gruppen, Patterns):** SYNC CORE liest die Slice-Geometrie aus Resolumes Advanced-Output-Datei (eine API dafür gibt es nicht) und
macht daraus adressierbare Bühnenelemente: benannte Gruppen über Selektoren, die einen umgebauten Aufbau überleben, Auto-Gruppen beim Laden, und
Step-Patterns in Takten und Beats statt in Millisekunden, also tempofest. Lichtfixtures liegen im selben Modell, damit ein Sweep Video und Licht als eine
Bewegung trifft. Pro Element gibt es eine Laufzeitkorrektur, damit eine Welle über unterschiedlich schnelle Signalketten gerade aussieht. Stand je Funktion:
[docs/STATUS.md § J](docs/STATUS.md).

## Highlights (measured, see [docs/TESTING.md](docs/TESTING.md))

| What | Result |
|---|---|
| Beat tracking, 4/4 electronic music 98–150 BPM (synthetic suite, 14 tracks) | beat F-measure **1.000**, mean phase error **0.2–1.3 ms**, BPM error ≤ 0.04 |
| Drum & bass 174 BPM | beat F 0.951, downbeat F 0.921 |
| Downbeat (bar position) | F **1.000** on all 4/4 styles incl. half-time and breakbeat |
| Analysis cost | ~200× real time on one core, **zero heap allocations** per audio block |
| Scheduled OSC send → UDP receive (loopback) | median **59–62 µs**, p99 < 0.3 ms |
| Beat-triggered OSC from live analysis, interval error | **0.12–0.14 ms** worst case |
| Source failover audio ↔ Pro DJ Link | phase-continuous, no beat jumps (tested end to end) |

## Quick start

```bash
# build & run all tests (Rust ≥ 1.88)
cargo test --release --workspace

# run the engine with the built-in test signal + Pro DJ Link listener
cargo run --release -p sync-core-cli -- run

# simulated CDJs that also serve track metadata (grid, cues, phrases), then run with announce on
#   sync-core djlink-sim --serve-metadata      (other terminal: sync-core run with djlink.announce = true)
# inspect a rekordbox USB export / query a real player
#   sync-core rekordbox inspect /Volumes/USB      sync-core db-query 192.168.1.11 123

# list audio/MIDI devices and network interfaces
cargo run --release -p sync-core-cli -- devices

# make a configuration with Resolume and MagicQ presets, then run it
cargo run --release -p sync-core-cli -- config -p resolume -p magicq --host 192.168.1.20 -o show.json
cargo run --release -p sync-core-cli -- run -c show.json

# desktop app (needs Node ≥ 20 and the Tauri system dependencies, see docs/INSTALL.md)
cd apps/desktop && npm install && npx tauri dev
```

## Repository layout

| Path | Contents |
|---|---|
| `crates/sc-types` | shared data model: observations, clock snapshot, musical events |
| `crates/sc-time` | monotonic time base, precise sleeping |
| `crates/sc-dsp` | real-time analysis: STFT, multiband onsets, tempo, PLL beat tracker, downbeat, sections |
| `crates/sc-clock` | master clock: phase slewing, snapping, bar alignment, free-wheel, tap tempo |
| `crates/sc-sync` | source health, arbitration (priority / auto / fixed), failover |
| `crates/sc-audio-io` | cpal input (ASIO/WASAPI/CoreAudio/ALSA/JACK), lock-free transfer, sample-clock mapping, WAV |
| `crates/sc-djlink` | Pro DJ Link receiver, master selection, dbserver metadata client (+ mock server), packet simulator |
| `crates/sc-track` | track data model: metadata, beat grid, cues, phrases, waveform preview |
| `crates/sc-rekordbox` | rekordbox USB/SD export import (`export.pdb` + ANLZ), track library |
| `crates/sc-show` | show engine: track-bound cues, phrase triggers, track triggers |
| `crates/sc-showkontrol` | TCNet layer mapping; live listener behind feature `tcnet` |
| `crates/sc-output` | OSC, MIDI, Art-Net, sACN outputs with scheduled sending and arming |
| `crates/sc-events` | trigger engine, MIDI clock / OSC state / DMX beat generators |
| `crates/sc-stage` | stage model: Resolume Advanced Output slices, named groups, step patterns in musical time |
| `crates/sc-adapters` | presets for Resolume, MadMapper, ONYX, MagicQ |
| `crates/sc-engine` | runtime: threads, config, MIDI-clock/MTC input, watchdog, metrics |
| `crates/sc-testgen` | deterministic synthetic music with ground truth + evaluation metrics |
| `apps/sync-core-cli` | `sync-core` command line |
| `apps/desktop` | Tauri 2 + React 19 desktop app |

## Documentation

* [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) – design, threads, real-time rules, algorithms
* [docs/INSTALL.md](docs/INSTALL.md) – building and installing on Windows, macOS, Linux
* [docs/INTERFACES.md](docs/INTERFACES.md) – configuration, commands, status, wire formats
* [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md) – Pro DJ Link, ShowKontrol/TCNet, ONYX, MagicQ, Resolume, MadMapper: sources and verification state
* [docs/STATUS.md](docs/STATUS.md) – implementation status of every feature
* [docs/TESTING.md](docs/TESTING.md) – test system and measured results
* [docs/ROADMAP.md](docs/ROADMAP.md) – phases, risks, next steps

## License

SYNC CORE is free software under the **GNU General Public License v3.0 or later**
(see [LICENSE](LICENSE)). Anyone who receives the app may use, study, change and pass
it on; whoever distributes it (also modified) must pass the complete source on under
the same licence.

The GPL is required by **Ableton Link**, which is built in through the official
SDK (Ableton AG, GPL-2.0-or-later; via the `rusty_link` crate). All other
dependencies are under GPL-compatible permissive licences (MIT, Apache-2.0, BSD,
ISC, Zlib, MPL-2.0, Unicode). Third-party protocol knowledge is credited in
[docs/INTEGRATIONS.md](docs/INTEGRATIONS.md).

Building without Ableton Link: `--no-default-features` on `sc-engine`/the CLI
leaves the `link` feature out.
