# Installation

## Requirements

| Component | Version |
|---|---|
| Rust | ≥ 1.88 (engine, CLI); ≥ 1.92 for the desktop app (Tauri 2.13). `rust-toolchain.toml` selects stable. |
| Node.js | ≥ 20 (desktop frontend only) |
| Linux | `libasound2-dev` (ALSA), `pkg-config`; for the desktop app also `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev` |
| macOS | Xcode command line tools |
| Windows | MSVC build tools; WebView2 (preinstalled on Windows 10/11) |

## Engine and CLI

```bash
cargo build --release -p sync-core-cli
./target/release/sync-core --help
```

Cargo features of `sync-core-cli` / `sc-engine`:

| Feature | Default | Effect |
|---|---|---|
| `device` | on | live audio input via cpal |
| `midi` | on | MIDI in/out via midir |
| `asio` | off | Windows ASIO host (needs the ASIO SDK, see the `cpal` documentation; set `CPAL_ASIO_DIR`) |
| `jack` | off | JACK host on Linux/macOS |
| `tcnet` | off | live ShowKontrol/TCNet node (pulls in tokio via the `tcnet` crate) |

```bash
cargo build --release -p sync-core-cli --features tcnet          # with ShowKontrol
cargo build --release -p sync-core-cli --features asio           # Windows, ASIO
```

## Desktop app

```bash
cd apps/desktop
npm install
npx tauri dev                       # development, hot reload
npx tauri build                     # installer/bundle in src-tauri/target/release/bundle
npx tauri build -- --features tcnet # with ShowKontrol
```

`npm run dev` alone opens the UI in a browser against a clearly marked
**simulation** (no engine) – useful for UI work only.

## Network setup

* **Pro DJ Link:** connect the computer to the same switch as the CDJs/XDJs.
  Players often use link-local addresses (169.254.x.x); give the computer an
  address in that subnet or use DHCP. SYNC CORE listens passively on UDP
  50000–50002 (no announcement is sent unless `djlink.announce` is enabled).
  Other DJ Link software (rekordbox, ShowKontrol, Beat Link Trigger) can run
  on the same machine: sockets are opened with `SO_REUSEADDR/SO_REUSEPORT`;
  if a port cannot be bound the reason is shown in the Sources tab.
* **TCNet:** ShowKontrol/Bridge and SYNC CORE must be in the same broadcast
  domain (UDP 60000–60002 + a unicast port, default 65023).
* **Art-Net:** default destination 2.255.255.255:6454 (Art-Net primary
  network broadcast) – set the node's unicast IP where possible.
* **sACN:** multicast 239.255.{universe high}.{universe low}:5568, or unicast.
* **Firewall:** allow inbound UDP 50000–50002 (DJ Link), 60000–60002 and 65023
  (TCNet), and outbound to your OSC/Art-Net/sACN targets.

## Audio setup

* Use the lowest stable buffer size (128–256 frames). The audio thread only
  copies samples; analysis runs on its own thread.
* Feed a **pre-fader, pre-effects** signal (booth/record out or a split of the
  master) so EQ kills and filters affect the analysis less.
* Windows: WASAPI is the default host; ASIO needs the `asio` feature. Output
  devices can be captured in loopback (marked "loopback" in the device list).
* Check `Log & Metrics` for analysis load, dropped samples and the measured
  sound-card clock drift.

## MIDI

* Windows has no virtual MIDI ports in the OS: use loopMIDI and select its port.
* macOS/Linux: an output can be created as a virtual port (`"virtual_port": true`).
