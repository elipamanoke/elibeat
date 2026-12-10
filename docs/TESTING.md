# Testing and measured results

```bash
cargo test --release --workspace -- --nocapture   # everything, prints measurements
cargo test --release -p sc-dsp --test accuracy -- --nocapture
cargo test --release -p sc-engine --test end_to_end -- --nocapture
./target/release/sync-core bench
```

Release mode matters for timing tests (`[profile.test]` uses opt-level 2).
Numbers below were measured in a Linux cloud container (shared CPU, no audio
hardware); on a dedicated show machine timing is expected to be equal or
better, but **must be re-measured there** (`sync-core bench`, Log & Metrics tab).

## Test system

| Layer | Tool |
|---|---|
| Synthetic music with exact ground truth | `sc-testgen`: deterministic drum/bass/chord synthesis, 9 styles, tempo ramps/jumps, breaks, silence, noise, loud leads, level changes, sample rates 44.1/48/96 kHz |
| Evaluation | `sc-testgen::eval`: beat/downbeat F-measure (±70 ms, MIREX convention), phase-error statistics |
| Real recordings | `sync-core analyze file.wav --truth beats.txt` (one beat per line: `time [beat-in-bar]`) |
| Test audio export | `sync-core gen-test-audio -o dir` writes 12 WAVs + annotations |
| DJ Link | packet builders + `Simulator` (multiple players, start/stop, master flag) over real UDP |
| TCNet | simulated layer snapshots with packet cadence and jitter |
| MIDI clock / MTC | synthetic byte streams with jitter |
| Outputs | byte-layout tests (Art-Net, sACN, MIDI, OSC round trip) and UDP loopback timing |
| Real-time safety | counting global allocator asserts zero allocations in `Analyzer::process` |
| End to end | engine with test-signal audio + DJ Link simulator + OSC receiver |

## Results (latest run)

### Audio analysis (`sc-dsp/tests/accuracy.rs`, scoring after 6 s acquisition)

| Track | Beat F | Phase mean / p95 | BPM err | Downbeat F |
|---|---|---|---|---|
| techno 128 | 1.000 | 0.6 / 0.9 ms | 0.01 | 1.000 |
| house 124 | 1.000 | 0.8 / 1.0 ms | 0.01 | 1.000 |
| progressive house 126 | 1.000 | 0.8 / 1.7 ms | 0.02 | 1.000 |
| melodic techno 122 | 1.000 | 0.7 / 0.9 ms | 0.01 | 1.000 |
| trance 138 | 1.000 | 0.9 / 1.6 ms | 0.02 | 1.000 |
| edm 150 | 1.000 | 0.7 / 1.2 ms | 0.02 | 1.000 |
| slow house 98 | 1.000 | 0.7 / 1.0 ms | 0.00 | 1.000 |
| breakbeat 130 (syncopated) | 1.000 | 1.0 / 2.1 ms | 0.02 | 1.000 |
| half-time 140 | 1.000 | 0.8 / 1.4 ms | 0.01 | 1.000 |
| drum & bass 174 | 0.951 | 8.6 / 1.5 ms | 0.02 | 0.921 |
| noisy house 125 | 1.000 | 0.2 / 0.4 ms | 0.01 | 1.000 |
| loud lead 128 | 1.000 | 0.7 / 1.0 ms | 0.01 | 1.000 |
| house at −30 dB / −1 dB gain | 1.000 / 1.000 | 0.6 / 0.9 ms mean | ≤ 0.03 | 1.000 |
| techno 132 @ 48 kHz / 96 kHz | 1.000 | 0.9 / 1.2 ms | 0.01 | 1.000 |
| break → drop 126 | 1.000 | 1.3 / 3.6 ms | 0.04 | 1.000 |
| silence gap 128 | 0.988 | 6.4 / 1.3 ms | 0.02 | 0.938 |
| tempo ramp 120→130 | 1.000 | 5.8 / 13.1 ms | 0.48 | 1.000 |
| tempo jump 124→132 | 1.000 | 4.9 / 48.7 ms | 0.48 | 1.000 |

(DnB and silence-gap "mean > p95" come from a few outliers right after
re-acquisition.) First lock after ≈ 4.5 s of music. Analysis speed 185–228×
real time; worst single 256-frame block 1.9 ms (33 % of its 5.8 ms budget,
on tempo re-estimation frames). Zero heap allocations per block.

Breaks are reported 1–1.5 bars after the kick stops (needs evidence of a
missing kick), drops within one beat of the kick's return.

### Clock and sync

* Failover audio ↔ DJ Link: no phase discontinuity (unit test asserts slew-only),
  end-to-end take-over and fail-back verified.
* Tap tempo, free-wheel decay, bar re-alignment by votes, snap after two large
  errors: `sc-clock` tests.

### Inputs

| Path | Result |
|---|---|
| DJ Link simulator → UDP loopback → listener | beat interval jitter 0.16–0.19 ms |
| TCNet beat-line reconstruction (50 ms cadence, 8 ms jitter) | mean 5.4 ms, max 10.6 ms |
| MIDI clock with 1 ms USB-like jitter | BPM error < 0.05, beat time error 0–1 ms |
| Sample-clock mapping | worst 120 µs |

### Outputs and end to end

| Path | Result |
|---|---|
| OSC scheduled send → loopback receive (`sync-core bench`, n=200) | median 62 µs, p95 132 µs, p99 286 µs, max 317 µs |
| OSC with 5 ms latency compensation (test) | median 59 µs, p95 114 µs, never early by > 0.2 ms |
| Audio test signal → analysis → clock → trigger → OSC (end to end) | beat interval error ≤ 0.14 ms |
| Core loop (1 kHz) | wake-up lateness mean 95 µs; work 2–3 µs per tick |
| MIDI clock generator | pulse times within 1 µs of the clock model |

### Track-aware show control

| Test | What it checks |
|---|---|
| `sc-djlink` dbserver unit tests + `client_against_mock` | message/field encoding round trips, menu paging, metadata, beat grid, cues, waveform, phrases via analysis tag against `MockDbServer` |
| `sc-rekordbox/tests/import.rs` | real `export.pdb` fixtures (one-song, bigger export) + synthetic ANLZ (grid, PCOB/PCO2 cues, PWAV, masked PSSI) |
| `sc-show` unit tests | cue enter/start/beat/end/exit, jumps without beat spam, phrase start/fill/end, track loaded/started/stopped/unloaded, filters |
| `sc-engine/tests/show.rs` (end to end) | simulated CDJ at 150 BPM + mock dbserver → metadata fetched → show cue over beats 9–13 fires start, 4 beats and end 400 ms apart; track trigger fires on load |
| UI | Players and Show tabs exercised in the browser mock with Playwright (no console errors; add cue + save show) |

Metadata fetch against the simulator (`djlink-sim --serve-metadata`): about 5 ms
for metadata, grid, cues, waveform and phrases.

### Other operating systems (GitHub Actions machines)

CI runs every test on Ubuntu, Windows and macOS and first prints the wake-up
precision of the machine (`sync-core timing-probe`; run it on a show machine before trusting it).

| | Linux (Ubuntu VM) | Windows (Server VM) | macOS (arm64 VM, 3 vCPU) |
|---|---|---|---|
| OSC scheduled send error | median 31 µs, p95 40 µs | median 38 µs, p95 79 µs | not measurable |
| Audio → OSC beat interval error | 0.13 ms | 0.30 ms | 19–30 ms |
| 1 ms OS sleep, actual | +0.08 ms | – | +2.5 … +5.5 ms |
| Spinning thread, longest time without CPU | 1.5 ms | – | 6.5–10.5 ms, 17–35 times per second |

Windows needed a fix to get there: without `timeBeginPeriod(1)` waits follow
the 15.6 ms system tick (OSC p95 was 5.6 ms, beat intervals 10 ms off).
On the macOS VM a thread that never sleeps still loses the CPU for up to
10 ms – the hypervisor, not the process, decides that – so the six timing
tests fail there while all other tests pass. A real Mac does not have that problem (measured with `sync-core timing-probe`,
Apple Silicon, 12 cores, macOS, 2026-12-10):

| | default thread | after `set_timing_thread` |
|---|---|---|
| OS sleep 10 ms / 200 ms, overshoot max | 2.6 ms / 5.0 ms | 2.5 ms / 3.4 ms |
| `sleep_until_precise`, worst of 1–200 ms | 9.9 ms (one outlier at 10 ms) | **0.37 ms** |
| Spinning thread, longest time without CPU | 0.06 ms | 0.11 ms |

`sync-core bench` on the same Mac (OSC scheduled send → loopback receive, n=200):

| Build | median | p95 | p99 | max |
|---|---|---|---|---|
| before the fix (whole waits up to 4 ms, 1 ms slack) | 198 µs | 430 µs | 1250 µs | 4757 µs |
| halving waits down to 1 ms, 1.5 ms slack, QoS on sender + receiver | 187 µs | 335 µs | 1028 µs | 2815 µs |

Same Mac, analysis: 197× real time, worst 256-frame block 2.2 ms (38 % of
its 5.8 ms budget). The remaining ~1 % of sends between 1 and 3 ms late are
well below one video frame (16.7 ms at 60 fps) and one DMX frame (~23 ms);
the loopback figure also includes the receiving thread's wake-up. Linux
reference: median 62 µs, p99 286 µs.

Plain sleeps on macOS overshoot by roughly a quarter of their length (timer
coalescing), which is why `sleep_until_precise` sleeps in halving steps and
timing threads run at QoS user-interactive. In CI these six tests run on macOS in an
informational step that may fail; every other test must pass there.

**Checking a real Mac:**

With the downloaded CLI (no Rust needed):

```bash
./sync-core timing-probe   # verdict line: expect "OK"
./sync-core bench          # OSC scheduling accuracy over loopback
```

From a checkout: `cargo test --workspace -- --test-threads=1` runs all tests,
including the timing tests.

### Not yet measured

* Real audio interfaces (round-trip latency, ASIO buffer sizes)
* Real CDJ/XDJ networks (incl. dbserver metadata and the analysis-tag request), real rekordbox ANLZ files, ShowKontrol, MIDI hardware
* Reaction of ONYX/MagicQ/Resolume/MadMapper to the messages (their own processing latency)
* Multi-hour soak test
