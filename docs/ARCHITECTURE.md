# Architecture

## Goals that shaped the design

1. **The clock never jumps.** Lighting and video react to beat edges; a wrong
   jump is worse than a slightly late beat. Sources only *steer* a single
   master clock, they never replace it.
2. **Predict, don't react.** Every trigger is scheduled *before* it is due,
   from the clock model, so outputs fire on the beat even though detection
   (audio ≈ 110–130 ms, network ≈ 1 ms) happens after it.
3. **Real-time safety.** Nothing in the audio callback allocates, locks or does
   I/O. The DSP's `process()` is allocation-free (asserted by a test with a
   counting allocator). The UI can stall without affecting timing.
4. **Fail safe.** Outputs start disarmed; disarming sends MIDI all-notes-off /
   stop and zeroes DMX. Lost sources fail over; with no source the clock
   free-wheels with decaying confidence.

## Data flow

```
audio driver ──(rtrb SPSC ring + capture stamps)──▶ sc-analysis thread
   cpal callback: no alloc / no lock                  Analyzer (sc-dsp) → beats, onsets, sections
                                                         │ SourceObservation{beat_time_ns, bpm, beat_in_bar, confidence}
DJ Link UDP threads (50000/1/2) ──▶ Received ──────────┤
TCNet thread (feature) ──▶ TcnetUpdate ─────────────────┤ crossbeam channel (bounded)
MIDI input callback ──▶ (t, bytes) ─────────────────────┤
                                                         ▼
                                   sc-core thread, 1 kHz
            ┌─ DjLinkState (players, master), MIDI clock / MTC decoders
            ├─ SyncEngine: health per source, arbitration, active source
            ├─ MasterClock: piecewise-linear beat model, slewing, snapping
            ├─ ClockSnapshot ──▶ shared (UI, 1 kHz)
            ├─ TriggerEngine: grid prediction (look-ahead), event rules
            └─ generators: MIDI clock, OSC state, DMX beat channels
                                                         │ Scheduled{output, due_ns, msg}
                                                         ▼
                         OutputManager: one worker thread per output
                         time-ordered heap, precise sleep, latency compensation,
                         arming, reconnect, timing statistics
```

## Time base

All timestamps are `MonoNs` (i64 nanoseconds of one process-wide monotonic
clock, `sc-time`). Audio sample positions are mapped to `MonoNs` by
`SampleClock`: a least-squares line fitted through the *lower envelope* of
(sample index, callback capture time) pairs. Callback scheduling jitter only
ever delays a timestamp, so the lower envelope recovers the true line; the fit
also measures the sound card's clock drift (ppm, shown in the UI). Measured
mapping error: 120 µs worst case under simulated jitter.

## Audio analysis (`sc-dsp`)

| Stage | Method | Parameters (default) |
|---|---|---|
| Framing | STFT, Hann window | N = 1024 (≤ 50 kHz SR; scaled above), hop N/4 ≈ 5.8 ms @ 44.1 kHz |
| Onset detection | multiband log-magnitude SuperFlux | bands 30–150 Hz, 150 Hz–1 kHz, 1–6 kHz, 6–16 kHz; adaptive EMA normalisation with floor |
| Onset classification | band dominance + attack + low-energy gate | kick / snare / hi-hat / other (kick vs. sub-bass: see STATUS) |
| Tempo | autocorrelation comb tempogram over 10 s | one octave 90–180 BPM, harmonic weights incl. bar lags, weak log-normal prior at 128 |
| Tempo smoothing | hysteresis | switch at 3.5 % deviation held for 6 estimates (1.5 s) |
| Beat phase | PLL beat tracker | comb acquisition over 8 beats, ±22 % search window, phase gain 0.25, period gain 0.04, re-acquisition every 4 beats |
| Downbeat | beat-synchronous features | chroma change (dedicated 4096-point STFT, 200–2500 Hz), half-time-aware snare backbeat, kick and air accents; 2-bar hysteresis |
| Sections | kick presence + RMS | silence (−50 dBFS / 0.5 s), break (no kick ≥ 1 bar), drop (kick returns) |
| Calibration | constant | +4 ms (removes the measured flux-onset bias) |

The one-octave tempo range makes half/double resolution deterministic (an 87
BPM half-time pattern is reported as 174). The user can halve/double at any
time, set the tempo manually, align the beat or set the downbeat.

## Master clock (`sc-clock`)

Beat position is a piecewise-linear function of time. For each observation of
the active source the clock computes the phase error (beats, wrapped to
±0.5) and:

* **slews** it out over `correction_beats` (2) by temporarily changing the rate
  by at most ±4 % — no discontinuity;
* **snaps** only if the error exceeds 0.3 beats on two consecutive
  observations (a real re-cue);
* adjusts tempo with a slew limit of 8 BPM/s, or **jumps** when the change
  exceeds 8 % (a different track);
* aligns bars by voting on the implied bar offset (`beat_in_bar` from the
  source) so a single wrong downbeat cannot move the bar;
* when observations stop, keeps running (**free-wheel**) with confidence
  halving every 8 s.

Sources never transfer their beat *counter*, only phase and bar position, which
makes failover between sources jump-free.

## Source arbitration (`sc-sync`)

Each source has: enabled, timeout (1.5 s), minimum confidence, latency offset,
`require_playing`. Modes:

* **Priority** (default DJ Link › ShowKontrol › Audio › MIDI clock › MTC › Manual):
  the first healthy source wins; switching *up* requires 1 s of stable health,
  failing over *down* is immediate.
* **Auto**: best `confidence × rank weight`, with hysteresis.
* **Fixed**: one source; if it fails, the clock free-wheels.

## Trigger engine (`sc-events`)

* Grid rules (every N beats/bars, downbeat, beat-in-bar, subdivisions 1/2…1/24)
  are computed from the snapshot for the window `[now, now + look-ahead]`
  (60 ms default) and scheduled at their exact predicted times plus the rule's
  offset (negative = lead).
* Event rules (drop, break, silence start/end, tempo change, BPM thresholds
  with hysteresis, player started/stopped, track changed, master changed,
  source changed, onset of a kind) fire on arrival, optionally quantised to the
  next beat/bar/subdivision with a grace window that snaps a late-detected
  event back to the grid point it belongs to.
* Dedupe: per rule the last fired grid key is remembered; clock corrections
  can never fire a grid point twice. Large jumps (re-start) reset it.
* Exclusive groups: at one grid point only the highest-priority rule of a group
  fires.
* Every firing is logged (rule, cause, due time, how far ahead it was scheduled).

## Outputs (`sc-output`)

One worker thread per output. Messages carry a due time; the worker keeps a
binary heap, wakes `due − latency_ms − 1 ms`, spins the last millisecond
(`sleep_until_precise`) and sends. Messages later than 50 ms are dropped and
counted. Statistics per output: sent, late drops, errors, send-time error
histogram. UDP outputs reconnect automatically every 2 s after an error.
DMX outputs keep a 512-slot universe, send on change and refresh at ≥ 1 Hz.

## Threads and priorities

| Thread | Blocking allowed | Notes |
|---|---|---|
| audio callback (cpal) | no | `push_interleaved`: copy + stamp only |
| `sc-analysis` | no long blocking | 256-sample blocks; publishes visuals at 30 Hz |
| `sc-core` | no | 1 kHz; measured mean work 2–3 µs per tick |
| `sc-out-*` | sleeps until due | one per output |
| DJ Link / TCNet / MIDI forwarders | yes | only forward into bounded channels |
| UI (Tauri) | yes | polls status (20 Hz) and clock (25 Hz) |

## Track-aware show control (`sc-track`, `sc-rekordbox`, `sc-show`)

```
CDJ status (announce) ──▶ DjLinkState: loaded track, beat number, pitch, on-air
        │ track changed                                          │ every core tick
        ▼                                                        ▼
sc-tracks thread: dbserver client per player IP ──▶ TrackData ──▶ ShowEngine.update(players)
  (metadata, grid, cues, waveform, phrases;          │ enrich from Library     │ ShowFired + Actions
   exponential retry, max 6 attempts)                 │ (imported USB export)   ▼
                                                                    trigger actions → OutputManager
```

* Track data is fetched off the core thread; the core only receives finished
  `TrackData` (boxed message) and never blocks on TCP.
* The track beat is estimated between status packets: +1 on each beat packet
  from the player, corrected by status packets, tolerant to a status packet
  that lags one beat behind.
* The show engine is evaluated only when a player's input fingerprint changes
  (track, beat, play state, on-air, master), so it costs nothing between beats.
* A jump of more than one beat (needle search, hot cue) fires
  entered/exited but no beat events.
* Tracks are identified by a signature (artist, title, duration) so show cues
  survive re-exports and work across USB sticks.

## Configuration and persistence

`EngineConfig` (JSON, `schema` = 1) is validated on load: unique output ids,
every rule action targets an existing output, look-ahead larger than the largest
output latency. The desktop app stores it in the OS config directory
(`…/de.elibeat.synccore/config.json`) and saves atomically (write + rename).
