# Integrations – sources, verification and limits

Rule followed throughout: **no invented interfaces.** Every address or packet
field used by SYNC CORE is listed here with its source and verification state.

| State | Meaning |
|---|---|
| **verified** | Byte layout checked against an independent implementation or the specification and covered by a test |
| **documented** | Taken from vendor documentation; not tested against the real product in this project |
| **documented – verify range** | Address documented; value range/semantics must be confirmed on the installed version |
| **user-mapped** | No documented interface found; SYNC CORE sends generic signals the user assigns with the product's learn function |

**Research note.** During development the vendor documentation sites
(resolume.com, docs.madmapper.com, chamsys.co.uk, obsidiancontrol.com,
djl-analysis.deepsymmetry.org) could not be fetched from the build
environment (blocked by its network policy). Statements marked "documented"
were taken from search-engine excerpts of those pages and from the public
documentation of the referenced open-source projects. **Before a show, verify
each address once against the installed version** (all four products have an
OSC/MIDI monitor or learn function); SYNC CORE's `test_rule` command fires a
single rule for exactly this purpose.

---

## Pioneer / AlphaTheta Pro DJ Link (input)

* **What it is:** the UDP protocol CDJ/XDJ players and DJM mixers use among
  themselves. It is not officially published by AlphaTheta; the de-facto
  reference is the community reverse-engineering effort *DJ Link Ecosystem
  Analysis* (Deep Symmetry, James Elliott) and the libraries built on it.
* **Ports:** 50000 (announce/keep-alive), 50001 (beat), 50002 (status).
* **Mode used by default: passive.** SYNC CORE only *listens* to broadcast beat
  packets (type 0x28), which every player sends on every beat with track BPM,
  pitch and beat-in-bar. Nothing is sent to the network.
* **Announce mode (opt-in):** creating a virtual player to receive CDJ status
  packets (play state, master flag, on-air) is implemented behind
  `djlink.announce`, defaulting to off, because joining the network as a
  device can interfere with real player numbering. Status packets also arrive
  passively when another application (e.g. rekordbox) causes the players to
  send them.
* **Field verification:** the per-field table in `crates/sc-djlink/src/packets.rs`
  marks each offset **V** (verified against the MIT-licensed `prodjlink-rs`
  0.2 crate) or **U** (community documentation only). Only V fields drive
  the clock (beat timing, BPM, pitch, beat-in-bar).
* **Master selection:** status packets' master flag when available, otherwise
  the player that has been sending beats continuously the longest; or a fixed
  player chosen by the user.
* **Timing:** a beat packet is sent at the beat; receive time − constant
  network latency (default 1 ms) is the beat time. Loopback jitter measured:
  ≤ 0.2 ms. Real-network jitter depends on the switch; it has **not** been
  measured on real players in this project.
* **Track metadata (dbserver, `crates/sc-djlink/src/dbserver.rs`):** with
  announce mode on, SYNC CORE asks the player that holds the media
  (`RemoteDBServer` port query on TCP 12523, then the reported port) for
  title/artist/key/duration/tempo (metadata menu 0x2002), the beat grid
  (0x2204), cue points (0x2104), the waveform preview (0x2004) and the
  song-structure tag (analysis-tag request 0x2c04 for `PSSI` in the `.EXT`
  file). The requesting device number must be 1–4: a free one is chosen, or a
  number other than the target's is borrowed. Layouts follow the community
  documentation (DJ Link Ecosystem Analysis) as remembered and cross-checked
  against an in-repo mock server; **the analysis-tag argument layout could not
  be checked against the reference during development** and is marked
  unverified. If it fails, phrases come from the imported library.
* **rekordbox export import (`crates/sc-rekordbox`):** reads `export.pdb` with
  the MIT-licensed `rekordbox-pdb` crate (tested on its real fixture exports)
  and parses the ANLZ files (`PQTZ` beat grid, `PCOB`/`PCO2` cues incl. colours
  and comments, `PWAV` preview, `PSSI` phrases incl. the XOR-masking of newer
  exports) with an own parser. Real ANLZ files were not available; tests use
  synthetic files written by the in-repo builder. Device Library Plus
  (`exportLibrary.db`, encrypted SQLite) is not supported.
* **Licensing:** the GPL-licensed `prolink-proto`, `prolink-rekordbox`,
  `rbox` and Beat Link (EPL) were used only as descriptions of facts (field
  offsets); no code was copied.

## ShowKontrol / TCNet (input)

* **Official interface:** ShowKontrol (TC Supply) publishes DJ deck data over
  **TCNet**, whose specification TC Supply publishes:
  *TCNet Link Specification* – https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf
  (URL as referenced by the `tcnet` crate).
* **Implementation:** the MIT/Apache-2.0 `tcnet` crate (0.1.2) joins the network
  as a *slave* node (passive; it does not control decks). SYNC CORE reads
  per-layer state: play state, BPM (×100), beat number, beat marker (position
  in bar), sync-master and on-air flags, track id.
* **Beat timing:** TCNet carries no explicit beat timestamp. SYNC CORE
  reconstructs the beat line from the times at which the beat counter changes
  (lower-envelope fit over 16 beats). In simulation with a 50 ms packet cadence
  and 8 ms jitter: mean error 5.4 ms, max 10.6 ms. Not yet measured against a
  real ShowKontrol installation.
* **Not used:** ShowKontrol's own timecode outputs (LTC/MTC/Art-Net timecode)
  are time, not tempo; MTC input is supported separately (display only).
  An OSC output of ShowKontrol could not be confirmed in its documentation and
  is therefore not relied upon.
* **Build:** feature `tcnet` (adds tokio). The mapping logic is tested without it.

## ChamSys MagicQ (output)

* **Interface:** OSC over UDP (MagicQ only accepts UDP OSC). Enable in
  *Setup → View Settings → Network* (OSC receive port).
* **Addresses used** (documented, MagicQ manual "OSC"):
  `/pb/{n}/go`, `/pb/{n}/flash` (1/0), `/pb/{n}` (fader level – verify range).
* **Limitation (documented):** MagicQ PC without ChamSys hardware restricts
  remote control of playbacks.
* **Preset:** example rules (every 4 bars → PB1 GO, drop → PB2 GO, break →
  PB3 GO) ship **disabled**.
* **Tempo:** no documented OSC address for a BPM/tap value was found;
  for tempo-locked chases use MIDI (beat note mapped in MagicQ) or MagicQ's
  own audio input. → user-mapped.

## Obsidian ONYX (output)

* No publicly documented OSC address for beat/tempo was found.
* **Preset (user-mapped):** MIDI notes on channel 1 – 60 beat, 61 downbeat,
  62 drop, 63 break – assigned in ONYX with MIDI learn (e.g. to a BPM tap or
  FX-group tap). On Windows route through loopMIDI.
* Alternative: DMX beat channels (Art-Net/sACN) patched as a utility fixture.

## Resolume Arena (output)

* **Interface:** OSC input (*Preferences → OSC*, default input port 7000).
* **Addresses** (Resolume manual, "OSC"; each parameter's address is shown in
  Arena via *Shortcuts → Edit OSC*):
  * `/composition/tempocontroller/tempo` – float, **normalised 0…1 over 20–500 BPM**
    (documented – verify range; the preset sends `bpm_normalized {min 20, max 500}`)
  * `/composition/tempocontroller/resync` – resync to beat 1 (documented – verify)
  * `/composition/columns/{n}/connect`, `/composition/layers/{l}/clips/{c}/connect` – documented
* **Preset:** tempo every beat + resync every bar enabled; drop → column 1
  disabled.
* **Alternative:** SYNC CORE MIDI clock → Arena "sync to MIDI clock".

## Resolume Advanced Output (input: stage geometry, read from file)

* **Why a file:** Arena's OSC and REST interfaces cover the composition
  (layers, clips, columns) but **not** the Advanced Output. No documented
  request returns screens or slices; Resolume's own forum carries this as an
  open feature request ("REST-API: Access to advanced output"). Third-party
  tools that know slice geometry read the same file; so, by all appearances,
  do the Hybrid Constructs plugins.
* **Files read** (`crates/sc-stage/src/advanced_output.rs`):
  * `<documents>/Resolume Arena/Presets/Advanced Output/<name>.xml` – a saved
    preset, root `XmlState` wrapping `ScreenSetup`. **Preferred:** written only
    when the user saves it.
  * `<documents>/Resolume Arena/Preferences/AdvancedOutput.xml` – the live
    setup, root `ScreenSetup`. Arena reads it at launch and **overwrites it on
    quit**, so a layout read from it is valid for that session only.
* **Verification state: verified against real files**, not against
  documentation – Resolume publishes no schema. The element and attribute names
  were read off two unmodified presets written by **Arena 7.21.0 (rev 37521)**,
  which ship as test fixtures; the tests assert screen names, slice ids, canvas
  regions, output rects, warp grids and output device kinds from them. Unknown
  elements are skipped and missing values stay empty, so a renamed element in a
  future version shows up as a gap, never as a wrong number.
* **Read per screen:** name, `uniqueId`, enabled, hidden, output device
  (`OutputDeviceDisplay`, `OutputDeviceVirtual`, `OutputDeviceSyphon`,
  `OutputDeviceNDI`; Spout, Blackmagic and DMX element names have not been
  observed and are kept verbatim as `Other`).
* **Read per slice:** name, `uniqueId`, enabled, `InputRect` (region of the
  composition canvas), `OutputRect` (place on the screen's raster), the Bezier
  control grid and homography of the warp, and the raw `Input Source` value.
* **Not derivable from the file, and therefore not invented:** which layer or
  clip is *visible* in a slice. A slice whose input is the composition shows
  whatever the layer stack composites into that canvas region. The
  `Input Source` string (observed: `0:1` for the composition, other indices for
  a single layer or an unassigned input) is stored raw and not interpreted.
* **DMX Lumiverses** (`DmxScreen`, `DmxSlice`, `OutputDeviceDmx`) are read as
  well: fixture definition UUID, start channel, pixel block (size, colour
  format, distribution, gamma), the canvas region each fixture samples, and the
  Lumiverse's framerate, delay, subnet and universe. Element names come from a
  real preset with a Lumiverse added by hand in **Arena 7.29.0 (rev 33052)**,
  which ships as a test fixture. Arena counts channels across the Lumiverse and
  starts a fixture in the next universe rather than splitting it, which
  `DmxSlice::universe_offset_and_address` follows.
* **Writing:** `sc_stage::lumiverse` can add a Lumiverse to an existing preset
  so Resolume drives the lamps from pixels of the composition, which lets a
  light chase run with no console at all. It inserts one `DmxScreen` block
  before `</screens>` and leaves every other byte of the file untouched, so the
  video screens, their warps and their outputs cannot change; a test asserts
  exactly that. The fixture *definition* is not in the preset, only a UUID
  reference, so a plan must name a definition that exists in the Fixture Editor
  library of the machine that loads the file. Three details are not optional,
  each learned from a crash: a `DmxScreen` carries `<guides>`; a `DmxSlice`'s
  `Params name="Output"` block starts with `Flip` and has **no** `Opacity`,
  unlike a screen's; and the `ParamFixturePixels` block must match the
  definition the UUID points at. Arena 7.29.0 took a file that got these wrong
  and died in its render thread (`pthread_mutex_lock` on a null pointer) while
  importing. A test now compares the generated element tree against one Arena
  wrote itself, and a contradicting pixel block is refused when the preset
  shows what the definition looks like.
* **Two further findings, from a second crash with the same stack.** First, the
  generated fixture instance ids were 32 hex digits but **not** valid RFC 4122
  version 4 UUIDs, which every id Arena writes is; a parser that rejects one
  yields a null instance, and that matches the crash. They are now generated
  with the version and variant nibbles forced, and checked. Second, an
  `OutputDeviceDmx` carries an `idHash` that Arena assigns at **runtime**: ten
  observed values match no common hash (FNV-1a, FNV-1, djb2, sdbm, CRC64) of
  the device id, and the three display outputs carry *consecutive* values. It
  cannot be derived, so it must not be invented.
* **Therefore the supported path is `add_to_lumiverse`:** create the Lumiverse
  and its DMX output once in Arena (Output, Advanced, add a DMX Lumiverse),
  export, and SYNC CORE adds only `DmxSlice` blocks to it. Then nothing is
  invented but each slice's `uniqueId`, which continues after the highest id
  already in the file, and its instance uuid. An id the plan brings itself is
  refused if the file already has it, and so is a Lumiverse name that two
  screens share (both tested). `inject`, which writes a whole new Lumiverse,
  is kept for the case where Arena turns out to accept an invented device
  identity, and is documented as unconfirmed; the `add_lumiverse` example
  runs it only when told to with `--new-lumiverse`, never by default.
* **What is proven without Arena:** fed the ids of a hand-made Lumiverse, the
  generator reproduces that block **byte for byte**; an independent XML parser
  confirms the written file is well formed and that the only added elements are
  the new slices; a generated slice matches an Arena-written one in all 82
  nodes and all attribute *names*, differing only in id, name, start channel,
  canvas position and instance uuid. **Verification state: `add_to_lumiverse`
  confirmed in Arena 7.29.0 (rev 33052) on 2026-12-10**: two slices added to a
  hand-made Lumiverse at channels 97 and 145 imported cleanly and sit at those
  addresses. `inject` (a whole new Lumiverse) remains unconfirmed and crashed
  twice. Import on a spare machine first, never on the show machine, and check
  the addresses before a show.
* **Playing a stage show into Resolume:** the video slices are addressed over
  OSC with a template the user maps (default `/sync-core/slice/{index}/level`,
  one float 0..1 per slice, `{id}`, `{label}` and `{screen}` also available;
  `{index}` is the slice's position among all video slices in file order, so
  it does not change when another slice is switched off or left out as not
  physical, tested).
  Resolume exposes layers, clips and columns over OSC, but no address for a
  single Advanced Output slice, so this is **user-mapped**, never presented as
  a Resolume address. The lamps of a Lumiverse do not need it: SYNC CORE sends
  them DMX directly (Art-Net/sACN), from the same frame.
* **Nothing else is written back.** Apart from that one added block, SYNC CORE
  only reads these files.

## MadMapper (output)

* **Interface:** OSC input (default port 8000) and OSCQuery. Parameter
  addresses are generated by MadMapper per project (copy them from the
  parameter's context menu).
* **Preset (user-mapped):** generic `/sync-core/beat`, `/sync-core/bar`,
  `/sync-core/bpm`, `/sync-core/drop` – assign with OSC learn. The OSC state
  stream (`/sync-core/phase` etc.) gives continuous ramps for modulation.

## MIDI controllers (Akai, Novation) – input + LED feedback

Facts taken from the vendor documents the user supplied (not from memory):

| Device | Document | Used facts |
|---|---|---|
| APC mini mk2 | *APC mini mk2 – Communication Protocol v1.0* (Akai) | pads note 0x00 (bottom-left)…0x3F (top-right); track buttons 0x64–0x6B, scene 0x70–0x77, shift 0x7A; faders CC 0x30–0x38; RGB LED = note-on, channel 0–6 brightness 10–100 %, velocity = 128-colour palette; single LEDs 0 off / 1 on / 2 blink; introduction SysEx `F0 47 7F 4F 60 00 04 00 …` |
| APC40 mkII | *APC40 Mk2 Communications Protocol v1.2* (Akai) | introduction `F0 47 7F 29 60 00 04 42 …` (Alternate Ableton Live mode); clip launch notes 0x00–0x27, scene 0x52–0x56; per-track buttons on channel = track; faders CC 7 ch 1–8, master CC 0x0E, crossfader 0x0F, knobs CC 0x10–0x17 / 0x30–0x37; tempo 0x0D and cue 0x2F relative; same palette as the APC mini mk2. **Not documented:** whether note 0x00 is the top or bottom clip row → *flip clip grid* |
| Launchpad X | *Launchpad X Programmer's Reference Manual* (Novation) | use the second port ("LPX MIDI"); programmer mode `F0 00 20 29 02 0C 0E 01 F7` (back: `…0E 00 F7`); grid notes 11–88 (row 1 bottom), side CC 19…89, top CC 91–98, logo 99; RGB SysEx `F0 00 20 29 02 0C 03 03 <index> <r> <g> <b> F7` (0–127) |
| Launch Control XL | *Launch Control XL Programmer's Reference Guide* (Novation) | LED SysEx `F0 00 20 29 02 11 78 <template> <index> <value> F7`; value = 16·green + red + 12; LED indices 0–23 knobs, 24–31/32–39 buttons, 40–47 side/navigation; templates 0–7 user, 8–15 factory. The factory template's note/CC numbers are **not** in the document → learn |

## Ableton Link (input + output)

* **Implementation:** official Link SDK (Ableton AG, dual licence GPL-2.0-or-later /
  proprietary) through the `rusty_link` crate 0.4.9, which builds the SDK's C
  wrapper `abl_link` with CMake. SYNC CORE uses it under the GPL; therefore the
  whole project is GPL-3.0-or-later. Build needs CMake, a C++ compiler and
  libclang (bindgen); GitHub's macOS/Windows/Ubuntu runners have them.
* **Guidelines** (`Ableton Link Guidelines.pdf` in the SDK): the name is always
  "Ableton Link" (two words, capital A and L), its state is "Enabled"/"Disabled";
  no badge or logo is used in the app.
* **Test plan** (`TEST-PLAN.md` in the SDK): TEMPO-2/-5 (enabling never changes an
  existing session / own tempo) are met by "manual tempo never leads"; TEMPO-4
  (20…999 BPM) by power-of-two folding. The rest needs LinkHut on a real network.

Launch Control 3 family (documents supplied by the user):

| Device | Document | Used facts |
|---|---|---|
| Launch Control XL 3 | *Launch Control XL 3 programmer's reference guide* v1.0 (Novation) | SysEx header `F0 00 20 29 02 15`; DAW mode on `9F 0C 7F` / off `9F 0C 00` on the DAW port; DAW-mode CC map (p.9 figure): encoders 13–20 / 21–28 / 29–36 and faders 5–12 on channel 16, buttons 37–44 / 45–52, Solo/Arm 65, Mute/Select 66, Function 104, Page 106/107, Track 103 (◀) / 102 (▶), Record 118, Play 116 on channel 1, Shift CC 63 on channel 7, Mode n/a; LED colour by CC on channel 1 (palette only as an image) or RGB SysEx `… 01 53 <index> <R> <G> <B> F7`. Screen: the same messages as the Launch Control 3 (p.13–14), device byte 15h. Port names from the user guide: "LCXL3 …", Windows MIDIIN2/MIDIOUT2. **Not stated:** RGB component range (0–127 assumed, 7-bit SysEx), hardware blink |
| Launch Control 3 | *Launch Control 3 programmer's reference guide* v1.1 and *user guide* v1.1 (Novation) | SysEx header `F0 00 20 29 02 16`; DAW mode on `9F 0C 7F` / off `9F 0C 00` on the DAW port (p.8); DAW-mode CC map (p.9 figure): encoders 13–20 / 21–28 on channel 16, buttons 37–44 on channel 1, Shift CC 63 on channel 7 (feature control 3Fh, p.17); LED colour by CC on channel 1 (palette p.12, only as an image) or RGB SysEx `… 01 53 <index> <R> <G> <B> F7`, encoder LEDs by their absolute-mode index (p.12); screen by SysEx (p.13–15): configure `… 04 <target> <config> F7`, text `… 06 <target> <field> <ASCII> F7`; SYNC CORE uses the stationary display 35h with arrangement 2 (title, name, value; config 62h keeps the device's own temporary displays) and brings it up with 7Fh; bitmaps are not used. Port names from the user guide p.54: "LC3 DAW" (macOS), MIDIIN2/MIDIOUT2 (LC3 1 MIDI) (Windows). **Not stated:** numbers of Page, Track, Function and Mode in DAW mode (learned), RGB component range (0–127 assumed, 7-bit SysEx), hardware blink. Mode 8 (user guide appendix p.66: encoders CC 13–28, buttons CC 37–44, channel 16) is no longer used |

## Pulse by Hybrid Constructs (reference only, not integrated)

Read from the vendor pages via web search (the site itself is blocked from the
build environment): beat detection from system audio or line-in with downbeat;
holds tempo through breaks (shown grey); tap / resync / half / double, a tap
always overrides the detector; "Classic" mode keeps the tempo within ±10 BPM of
the last tap and never moves the downbeat by itself, a DETECT button suggests a
new tempo; outputs Ableton Link, MIDI clock + mappable MIDI, OSC and "PulseNet"
(beat shared with every machine on the network); grandMA3 and Resolume
plugins; latency compensation; custom colours. Sources:
hybridconstructs.com/pulse, /pulse/whats-new, /support/pulse/overview,
/support/pulse/audio-preferences, /product/pulsecontrol, /product/pulsecolor.
Ideas adopted into the ROADMAP (phase 11), no code or protocol taken.

## HeadsUp by Hybrid Constructs (reference only, not integrated)

Read from the vendor's site/search snippets (the site itself was not reachable
from the build environment): a timecode monitor for live shows. Cues are marked
on the audio track; LTC, MTC or Art-Net timecode (or an internal clock) runs
the show; each department (lighting, video, stage manager) sees only its own
cues with a countdown (last 3 s counted); any browser on the local network is a
display; acts can be pushed back and later cues follow; notes to all screens or
one department; the server runs locally (no internet). macOS and Windows.
Its network protocol is not published, so SYNC CORE does not talk to HeadsUp;
the peer link in ROADMAP phase 10 is SYNC CORE's own design with similar goals.

## Generic protocols (verified by byte-layout tests)

* **Art-Net 4 ArtDmx** – "Art-Net\0", OpCode 0x5000 LE, ProtVer 14,
  sequence, physical, SubUni, Net, length BE (even, 2–512), data; port 6454.
* **sACN / ANSI E1.31** – root layer (preamble 0x0010, "ASC-E1.17", vector 4,
  CID), framing layer (vector 2, source name, priority, sync address,
  sequence, options, universe), DMP layer (0x02, 0xa1, first address 0,
  increment 1, count 513, start code 0); multicast 239.255.hi.lo:5568.
* **MIDI 1.0** – channel voice messages, real-time clock/transport, SPP, MTC.
* **OSC 1.0** – via `rosc`.

## Third-party code and licences

| Crate | Licence | Used for |
|---|---|---|
| cpal | Apache-2.0 | audio input |
| realfft / rustfft | MIT/Apache-2.0 | FFT |
| rtrb | MIT/Apache-2.0 | lock-free ring buffer |
| rosc | MIT/Apache-2.0 | OSC encoding |
| midir | MIT | MIDI I/O |
| tcnet (optional) | MIT/Apache-2.0 | TCNet |
| rekordbox-pdb | MIT | `export.pdb` parsing (test fixtures from the same crate) |
| quick-xml | MIT | Resolume Advanced Output XML parsing |
| socket2, crossbeam, parking_lot, serde, clap, hound, tauri, react | MIT/Apache-2.0 | infrastructure |

`prodjlink-rs` (MIT) was used as a reference for packet offsets only; no code
was copied.
