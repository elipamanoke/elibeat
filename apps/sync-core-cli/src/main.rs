//! `sync-core` – command line front end of SYNC CORE.

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use sc_dsp::{AnalysisEventKind, Analyzer, AnalyzerConfig};
use sc_engine::{AudioSource, Command, Engine, EngineConfig};
use sc_testgen::eval::{DEFAULT_TOLERANCE_S, f_measure, parse_annotation, phase_stats, window};
use std::io::{BufRead, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(
    name = "sync-core",
    version,
    about = "SYNC CORE – real-time audio & DJ show synchronization engine"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum RbCmd {
    /// Show what SYNC CORE reads from a medium (folder that contains PIONEER/).
    Inspect {
        root: PathBuf,
        /// Details (cues, phrases) for this rekordbox track id.
        #[arg(long)]
        track: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// Import a medium into a library file (merged by track signature).
    Import {
        root: PathBuf,
        #[arg(short, long, default_value = "library.json")]
        library: PathBuf,
    },
    /// Dump one ANLZ file (.DAT / .EXT).
    Anlz { file: PathBuf },
}

#[derive(Subcommand)]
enum Cmd {
    /// List audio inputs, MIDI ports and network interfaces.
    Devices,
    /// Run the engine. Interactive keys on stdin: t=tap d=downbeat b=beat a=arm all x=disarm all h=halve 2=double q=quit
    Run {
        /// Engine configuration (JSON). Without it a demo configuration is used.
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Override the audio source with a WAV file (looped).
        #[arg(long)]
        wav: Option<PathBuf>,
        /// Override the audio source with the built-in test signal at this BPM.
        #[arg(long)]
        test_signal: Option<f64>,
        /// Arm all outputs at start (default: disarmed).
        #[arg(long)]
        arm: bool,
        /// Stop after this many seconds.
        #[arg(long)]
        duration: Option<f64>,
        /// Print full status JSON instead of the status line.
        #[arg(long)]
        json: bool,
    },
    /// Write a configuration template (optionally with a target preset).
    Config {
        /// Preset: resolume, madmapper, magicq, onyx (repeatable).
        #[arg(short, long)]
        preset: Vec<String>,
        /// Target host for OSC presets.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Analyse a WAV file offline (as fast as possible) and optionally score it.
    Analyze {
        wav: PathBuf,
        /// Beat annotation: one beat per line "time [beat-in-bar]".
        #[arg(long)]
        truth: Option<PathBuf>,
        /// Seconds excluded from scoring (acquisition time).
        #[arg(long, default_value_t = 6.0)]
        skip: f64,
        /// Print every beat.
        #[arg(long)]
        beats: bool,
        #[arg(long)]
        json: bool,
    },
    /// Render the synthetic test scenarios (WAV + beat annotation).
    GenTestAudio {
        #[arg(short, long, default_value = "test-audio")]
        out: PathBuf,
    },
    /// Simulate Pro DJ Link players (beat + status packets).
    DjlinkSim {
        #[arg(long, default_value_t = 128.0)]
        bpm: f64,
        #[arg(long, default_value_t = 2)]
        players: u8,
        /// Destination IP (broadcast address of the DJ Link network, or 127.0.0.1).
        #[arg(long, default_value = "127.0.0.1")]
        target: Ipv4Addr,
        #[arg(long, default_value_t = 30.0)]
        duration: f64,
        /// Also simulate the players' dbserver (track metadata, beat grid,
        /// cues) on 127.0.0.1, port query on 12523.
        #[arg(long)]
        serve_metadata: bool,
    },
    /// rekordbox export tools: inspect / import a USB stick, dump ANLZ files.
    Rekordbox {
        #[command(subcommand)]
        cmd: RbCmd,
    },
    /// Ask a player's dbserver for the metadata of a track (diagnostics).
    DbQuery {
        /// IP address of the player that has the media.
        ip: IpAddr,
        /// rekordbox track id (from the player's status).
        track: u32,
        /// Slot: 2 = SD, 3 = USB.
        #[arg(long, default_value_t = 3)]
        slot: u8,
        /// Device number to use in requests (1–4, not used by a real player).
        #[arg(long, default_value_t = 4)]
        device: u8,
        #[arg(long)]
        json: bool,
    },
    /// Print received Pro DJ Link packets and player state.
    DjlinkMonitor {
        #[arg(long, default_value_t = 30.0)]
        duration: f64,
    },
    /// Benchmarks: analysis speed and output scheduling accuracy.
    Bench,
    /// How precisely this machine wakes threads (check a show machine).
    TimingProbe,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    match Cli::parse().cmd {
        Cmd::Devices => devices(),
        Cmd::Run {
            config,
            wav,
            test_signal,
            arm,
            duration,
            json,
        } => run(config, wav, test_signal, arm, duration, json),
        Cmd::Config { preset, host, out } => config_template(preset, host, out),
        Cmd::Analyze {
            wav,
            truth,
            skip,
            beats,
            json,
        } => analyze(wav, truth, skip, beats, json),
        Cmd::GenTestAudio { out } => gen_test_audio(out),
        Cmd::DjlinkSim {
            bpm,
            players,
            target,
            duration,
            serve_metadata,
        } => djlink_sim(bpm, players, target, duration, serve_metadata),
        Cmd::Rekordbox { cmd } => rekordbox(cmd),
        Cmd::DbQuery {
            ip,
            track,
            slot,
            device,
            json,
        } => db_query(ip, track, slot, device, json),
        Cmd::DjlinkMonitor { duration } => djlink_monitor(duration),
        Cmd::Bench => bench(),
        Cmd::TimingProbe => {
            sc_time::probe::report();
            Ok(())
        }
    }
}

fn devices() -> Result<()> {
    #[cfg(feature = "device")]
    {
        println!("Audio inputs:");
        for d in sc_audio_io::device::list_devices() {
            println!(
                "  [{}] {}{}{} – {} ch, {} Hz",
                d.host,
                d.name,
                if d.is_default { " (default)" } else { "" },
                if d.loopback { " (loopback)" } else { "" },
                d.channels,
                d.default_sample_rate
            );
        }
    }
    #[cfg(feature = "midi")]
    {
        println!("MIDI inputs:");
        for p in sc_engine::midi_in::live::list_ports() {
            println!("  {p}");
        }
        println!("MIDI outputs:");
        match sc_output::midi::list_ports() {
            Ok(ps) => ps.iter().for_each(|p| println!("  {p}")),
            Err(e) => println!("  (unavailable: {e})"),
        }
    }
    println!("Network interfaces (for Pro DJ Link / Art-Net / sACN):");
    for i in sc_djlink::listener::list_interfaces() {
        println!("  {:?}", i);
    }
    Ok(())
}

fn run(
    config: Option<PathBuf>,
    wav: Option<PathBuf>,
    test_signal: Option<f64>,
    arm: bool,
    duration: Option<f64>,
    json: bool,
) -> Result<()> {
    let mut cfg = match &config {
        Some(p) => EngineConfig::load(p).with_context(|| format!("loading {}", p.display()))?,
        None => {
            eprintln!(
                "no --config given: running the demo configuration (test signal + Pro DJ Link)"
            );
            EngineConfig::demo()
        }
    };
    if let Some(w) = wav {
        cfg.audio = AudioSource::File {
            path: w,
            looped: true,
        };
    }
    if let Some(b) = test_signal {
        cfg.audio = AudioSource::TestSignal {
            style: sc_testgen::Style::Techno,
            bpm: b,
        };
    }
    let engine = Engine::start(cfg)?;
    if arm {
        engine.command(Command::ArmAll(true));
    }
    // stdin control
    let (ktx, krx) = crossbeam_channel::unbounded::<String>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if ktx.send(l).is_err() {
                break;
            }
        }
    });
    let t0 = Instant::now();
    let mut log_seq = 0;
    loop {
        std::thread::sleep(Duration::from_millis(100));
        while let Ok(l) = krx.try_recv() {
            match l.trim() {
                "t" => engine.command(Command::Tap),
                "d" => engine.command(Command::DownbeatNow),
                "b" => engine.command(Command::BeatNow),
                "a" => engine.command(Command::ArmAll(true)),
                "x" => engine.command(Command::ArmAll(false)),
                "h" => engine.command(Command::HalveTempo),
                "2" => engine.command(Command::DoubleTempo),
                "q" => return Ok(()),
                other if other.starts_with('{') => match serde_json::from_str::<Command>(other) {
                    Ok(c) => engine.command(c),
                    Err(e) => eprintln!("bad command: {e}"),
                },
                _ => {}
            }
        }
        for e in engine.log.since(log_seq) {
            log_seq = e.seq;
            eprintln!(
                "\r{:>9.3}s {:?} [{}] {}",
                e.t_ms / 1e3,
                e.level,
                e.module,
                e.message
            );
        }
        if let Some(s) = engine.status() {
            if json {
                println!("{}", serde_json::to_string(&s)?);
            } else {
                let c = &s.clock;
                let (bar, beat, six) = c.bbt();
                let armed = s.outputs.iter().filter(|o| o.armed).count();
                print!(
                    "\r{:>7.2} BPM  {:>4}.{}.{}  {:<10} {:<9} conf {:>3.0}%  audio {:>6} det {:>5.1} ms  out {}/{} armed   ",
                    c.bpm,
                    bar,
                    beat,
                    six,
                    s.active_source.map(|k| k.label()).unwrap_or("-"),
                    format!("{:?}", c.status),
                    c.confidence * 100.0,
                    s.audio.bpm.map(|b| format!("{b:.1}")).unwrap_or("-".into()),
                    s.metrics.source_latency_ms.unwrap_or(0.0),
                    armed,
                    s.outputs.len()
                );
                std::io::stdout().flush()?;
            }
        }
        if duration.is_some_and(|d| t0.elapsed().as_secs_f64() > d) {
            println!();
            return Ok(());
        }
    }
}

fn config_template(presets: Vec<String>, host: String, out: Option<PathBuf>) -> Result<()> {
    let mut cfg = EngineConfig::default();
    for p in &presets {
        let pr = match p.as_str() {
            "resolume" => sc_adapters::resolume(&host, 7000),
            "madmapper" => sc_adapters::madmapper(&host, 8000),
            "magicq" => sc_adapters::magicq(&host, 8000),
            "onyx" => sc_adapters::onyx("loopMIDI"),
            other => bail!("unknown preset '{other}' (resolume, madmapper, magicq, onyx)"),
        };
        for n in &pr.setup_notes {
            eprintln!("[{}] {n}", pr.name);
        }
        cfg.outputs.extend(pr.outputs);
        cfg.rules.extend(pr.rules);
    }
    cfg.validate()?;
    let s = serde_json::to_string_pretty(&cfg)?;
    match out {
        Some(p) => std::fs::write(&p, s).with_context(|| format!("writing {}", p.display()))?,
        None => println!("{s}"),
    }
    Ok(())
}

fn analyze(
    wav: PathBuf,
    truth: Option<PathBuf>,
    skip: f64,
    print_beats: bool,
    json: bool,
) -> Result<()> {
    let (samples, sr) = sc_audio_io::file::load_wav_mono(&wav)
        .with_context(|| format!("reading {}", wav.display()))?;
    let dur = samples.len() as f64 / sr as f64;
    let mut a = Analyzer::new(sr, AnalyzerConfig::default());
    let mut ev = Vec::new();
    let mut beats: Vec<(f64, u8, f64, f32)> = Vec::new();
    let mut sections = Vec::new();
    let t = Instant::now();
    for block in samples.chunks(512) {
        ev.clear();
        a.process(block, &mut ev);
        for e in &ev {
            let ts = e.sample_pos / sr as f64;
            match &e.kind {
                AnalysisEventKind::Beat {
                    beat_in_bar,
                    bpm,
                    confidence,
                    ..
                } => beats.push((ts, *beat_in_bar, *bpm, *confidence)),
                AnalysisEventKind::Section(s) => sections.push((ts, format!("{s:?}"))),
                _ => {}
            }
        }
    }
    let el = t.elapsed().as_secs_f64();
    let mut report = serde_json::json!({
        "file": wav.display().to_string(),
        "duration_s": dur,
        "realtime_factor": dur / el,
        "beats": beats.len(),
        "final_bpm": a.state().bpm,
        "sections": sections,
    });
    if !json {
        println!(
            "{}: {:.1} s, analysed {:.0}× real time",
            wav.display(),
            dur,
            dur / el
        );
        println!(
            "final BPM {:?}, {} beats",
            a.state().bpm.map(|b| (b * 100.0).round() / 100.0),
            beats.len()
        );
        for (t, s) in &sections {
            println!("  {t:>8.2} s  {s}");
        }
        if print_beats {
            for (t, b, bpm, c) in &beats {
                println!("  {t:>9.3}  {}  {bpm:>7.2}  {c:.2}", b + 1);
            }
        }
    }
    if let Some(tp) = truth {
        let ann = parse_annotation(&std::fs::read_to_string(&tp)?);
        let end = dur - 1.0;
        let rb = window(&ann.iter().map(|a| a.0).collect::<Vec<_>>(), skip, end);
        let eb = window(&beats.iter().map(|b| b.0).collect::<Vec<_>>(), skip, end);
        let f = f_measure(&rb, &eb, DEFAULT_TOLERANCE_S);
        let ph = phase_stats(&rb, &eb);
        let rd = window(
            &ann.iter()
                .filter(|a| a.1 == Some(1))
                .map(|a| a.0)
                .collect::<Vec<_>>(),
            skip + 8.0,
            end,
        );
        let ed = window(
            &beats
                .iter()
                .filter(|b| b.1 == 0)
                .map(|b| b.0)
                .collect::<Vec<_>>(),
            skip + 8.0,
            end,
        );
        let fd = f_measure(&rd, &ed, DEFAULT_TOLERANCE_S);
        report["beat_f"] = serde_json::to_value(f)?;
        report["phase"] = serde_json::to_value(ph)?;
        report["downbeat_f"] = serde_json::to_value(fd)?;
        if !json {
            println!(
                "beat F {:.3} (P {:.3} R {:.3}), phase error mean {:.1} ms p95 {:.1} ms, downbeat F {:.3}",
                f.f, f.precision, f.recall, ph.mean_abs_ms, ph.p95_abs_ms, fd.f
            );
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    }
    Ok(())
}

fn gen_test_audio(out: PathBuf) -> Result<()> {
    use sc_testgen::{Style, scenarios as s};
    std::fs::create_dir_all(&out)?;
    let list = vec![
        ("techno_128", s::constant(Style::Techno, 128.0, 48)),
        ("house_124", s::constant(Style::House, 124.0, 48)),
        ("trance_138", s::constant(Style::Trance, 138.0, 48)),
        ("dnb_174", s::constant(Style::DrumAndBass, 174.0, 48)),
        ("breakbeat_130", s::constant(Style::Breakbeat, 130.0, 48)),
        ("halftime_140", s::constant(Style::HalfTime, 140.0, 48)),
        ("break_and_drop_126", s::break_and_drop(126.0)),
        ("tempo_ramp_120_130", s::tempo_ramp(120.0, 130.0)),
        ("tempo_jump_124_132", s::tempo_jump(124.0, 132.0)),
        ("silence_gap_128", s::silence_gap(128.0)),
        ("loud_lead_128", s::loud_lead(128.0)),
        ("noisy_techno_128", s::noisy(Style::Techno, 128.0, 0.2)),
    ];
    for (name, spec) in list {
        let r = sc_testgen::render(&spec);
        let w = out.join(format!("{name}.wav"));
        r.write_wav(&w)?;
        std::fs::write(out.join(format!("{name}.beats.txt")), r.beats_annotation())?;
        println!("{} ({:.1} s)", w.display(), r.duration());
    }
    Ok(())
}

/// A simulated track with beat grid, cues and phrases (for `djlink-sim`).
fn sim_track(id: u32, bpm: f64) -> sc_track::TrackData {
    use sc_track::*;
    let period = 60_000.0 / bpm;
    let beats = 1024u32;
    let kinds = [
        "intro", "up", "down", "up", "chorus", "down", "chorus", "outro",
    ];
    TrackData {
        meta: TrackMeta {
            rekordbox_id: id,
            title: format!("Simulated Track {id}"),
            artist: "SYNC CORE Simulator".into(),
            genre: "Techno".into(),
            key: "8A".into(),
            duration_s: (beats as f64 * period / 1000.0) as u32,
            tempo: bpm,
            ..Default::default()
        },
        grid: Some(BeatGrid::new(
            (0..beats)
                .map(|i| GridBeat {
                    beat_in_bar: (i % 4 + 1) as u8,
                    tempo_x100: (bpm * 100.0).round() as u16,
                    time_ms: (i as f64 * period) as u32,
                })
                .collect(),
        )),
        cues: vec![Cue {
            kind: CueKind::Hot,
            hot_cue: 1,
            time_ms: (64.0 * period) as u32,
            loop_end_ms: None,
            comment: "Drop".into(),
            color: None,
        }],
        phrases: kinds
            .iter()
            .enumerate()
            .map(|(i, k)| Phrase {
                start_beat: 1 + i as u32 * 128,
                end_beat: 1 + (i as u32 + 1) * 128,
                kind: k.to_string(),
                fill_start_beat: Some((i as u32 + 1) * 128 - 7),
            })
            .collect(),
        mood: Some(PhraseMood::High),
        waveform: Some(WaveformPreview {
            heights: (0..400).map(|i| ((i * 7) % 24 + 6) as u8).collect(),
            whiteness: vec![3; 400],
        }),
        source: "simulator".into(),
    }
}

fn djlink_sim(bpm: f64, players: u8, target: Ipv4Addr, duration: f64, serve: bool) -> Result<()> {
    use sc_djlink::simulator::{SimPlayer, Simulator};
    let _db = if serve {
        let tracks = (1..=players.max(1))
            .map(|d| (100 + d as u32, sim_track(100 + d as u32, bpm)))
            .collect();
        let db = sc_djlink::dbserver_mock::MockDbServer::start_on(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            sc_djlink::dbserver::PORT_QUERY_PORT,
            1,
            tracks,
        )?;
        println!(
            "simulated dbserver: port query {}, dbserver {} (phrases are not served by a player; import a library for them)",
            db.port_query_addr, db.db_addr
        );
        Some(db)
    } else {
        None
    };
    let ps = (1..=players.max(1))
        .map(|d| SimPlayer {
            device: d,
            bpm,
            pitch: 1.0,
            master: d == 1,
            track_id: 100 + d as u32,
            start_s: (d - 1) as f64 * 0.5,
            stop_s: None,
        })
        .collect();
    let beat: SocketAddr = (target, sc_djlink::packets::PORT_BEAT).into();
    let status: SocketAddr = (target, sc_djlink::packets::PORT_STATUS).into();
    let broadcast = target.octets()[3] == 255 || target.is_broadcast();
    let sim = Simulator::start(ps, beat, Some(status), broadcast)?;
    println!("simulating {players} player(s) at {bpm} BPM → {target} for {duration} s");
    std::thread::sleep(Duration::from_secs_f64(duration));
    println!("{} packets sent", sim.stop());
    Ok(())
}

fn rekordbox(cmd: RbCmd) -> Result<()> {
    match cmd {
        RbCmd::Inspect { root, track, json } => {
            let (tracks, rep) = sc_rekordbox::import_export(&root)?;
            if json {
                match track {
                    Some(id) => println!(
                        "{}",
                        serde_json::to_string_pretty(
                            &tracks.iter().find(|t| t.meta.rekordbox_id == id)
                        )?
                    ),
                    None => println!("{}", serde_json::to_string_pretty(&rep)?),
                }
                return Ok(());
            }
            println!("export: {}", rep.export.display());
            println!(
                "{} tracks, {} with beat grid, {} with cues, {} with phrases, {} without analysis files",
                rep.tracks, rep.with_grid, rep.with_cues, rep.with_phrases, rep.missing_analysis
            );
            for w in &rep.warnings {
                println!("warning: {w}");
            }
            for t in &tracks {
                if track.is_some_and(|id| id != t.meta.rekordbox_id) {
                    continue;
                }
                println!(
                    "{:>6}  {} — {}  [{} {:.2} BPM {}:{:02}]  grid {}  cues {}  phrases {}",
                    t.meta.rekordbox_id,
                    t.meta.artist,
                    t.meta.title,
                    t.meta.key,
                    t.meta.tempo,
                    t.meta.duration_s / 60,
                    t.meta.duration_s % 60,
                    t.grid.as_ref().map_or(0, |g| g.len()),
                    t.cues.len(),
                    t.phrases.len()
                );
                if track.is_some() {
                    for c in &t.cues {
                        let beat = t.grid.as_ref().and_then(|g| g.beat_at_ms(c.time_ms as f64));
                        println!(
                            "        cue {} {:?} at {} ms (beat {:?}) {}",
                            c.label(),
                            c.kind,
                            c.time_ms,
                            beat,
                            c.comment
                        );
                    }
                    for p in &t.phrases {
                        println!(
                            "        phrase {:<8} beats {}..{} fill {:?}",
                            p.kind, p.start_beat, p.end_beat, p.fill_start_beat
                        );
                    }
                    println!("        signature: {}", t.meta.signature());
                }
            }
        }
        RbCmd::Import { root, library } => {
            let mut lib = if library.exists() {
                sc_rekordbox::Library::load(&library)?
            } else {
                sc_rekordbox::Library::default()
            };
            let (tracks, rep) = sc_rekordbox::import_export(&root)?;
            let (a, u) = lib.merge(tracks);
            lib.save(&library)?;
            println!(
                "{}: {} tracks ({a} new, {u} updated, {} with phrases) → {} ({} tracks)",
                rep.export.display(),
                rep.tracks,
                rep.with_phrases,
                library.display(),
                lib.len()
            );
        }
        RbCmd::Anlz { file } => {
            let b = std::fs::read(&file)?;
            for t in sc_rekordbox::anlz::tags(&b)? {
                println!(
                    "{}  header {}  body {} bytes",
                    t.name(),
                    t.header_len,
                    t.body.len()
                );
            }
            let d = sc_rekordbox::anlz::parse(&b)?;
            println!("path: {:?}", d.path);
            println!(
                "beat grid: {} beats",
                d.grid.as_ref().map_or(0, |g| g.len())
            );
            if let Some(g) = &d.grid {
                for b in g.beats.iter().take(8) {
                    println!(
                        "    beat {} at {} ms, {:.2} BPM",
                        b.beat_in_bar,
                        b.time_ms,
                        b.tempo_x100 as f64 / 100.0
                    );
                }
            }
            for c in d.cues() {
                println!(
                    "cue {} {:?} {} ms {:?} {:?} {}",
                    c.label(),
                    c.kind,
                    c.time_ms,
                    c.loop_end_ms,
                    c.color,
                    c.comment
                );
            }
            println!("phrases (mood {:?}, masked {}):", d.mood, d.phrases_masked);
            for p in &d.phrases {
                println!(
                    "    {:<8} {}..{} fill {:?}",
                    p.kind, p.start_beat, p.end_beat, p.fill_start_beat
                );
            }
            println!(
                "waveform preview: {} columns",
                d.waveform.as_ref().map_or(0, |w| w.heights.len())
            );
        }
    }
    Ok(())
}

fn db_query(ip: IpAddr, track: u32, slot: u8, device: u8, json: bool) -> Result<()> {
    let mut c = sc_djlink::dbserver::DbClient::connect(ip, device, Duration::from_secs(3))?;
    println!("connected, server is device {}", c.server_device);
    let t0 = Instant::now();
    let d = c.track_data(slot, track)?;
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    c.disconnect();
    if json {
        println!("{}", serde_json::to_string_pretty(&d)?);
    } else {
        println!(
            "{} — {}  [{} {:.2} BPM {} s]  grid {} beats, {} cues, waveform {}  ({ms:.0} ms)",
            d.meta.artist,
            d.meta.title,
            d.meta.key,
            d.meta.tempo,
            d.meta.duration_s,
            d.grid.as_ref().map_or(0, |g| g.len()),
            d.cues.len(),
            d.waveform.is_some()
        );
    }
    Ok(())
}

fn djlink_monitor(duration: f64) -> Result<()> {
    let (tx, rx) = crossbeam_channel::unbounded();
    let l = sc_djlink::DjLinkListener::start(&sc_djlink::DjLinkConfig::default(), tx);
    for e in &l.errors {
        eprintln!("warning: {e}");
    }
    let mut st = sc_djlink::DjLinkState::new(sc_djlink::MasterMode::Auto, 0.0);
    let end = Instant::now() + Duration::from_secs_f64(duration);
    while Instant::now() < end {
        if let Ok(r) = rx.recv_timeout(Duration::from_millis(100)) {
            let o = st.handle(r.recv_ns, Some(r.src.ip()), &r.packet);
            println!(
                "{:>14} {} {:?}{}",
                r.recv_ns / 1000,
                r.src,
                r.packet,
                if o.is_some() { "  ← master beat" } else { "" }
            );
        }
        st.tick(sc_time::now_ns());
    }
    println!("players: {:#?}", st.players.values().collect::<Vec<_>>());
    Ok(())
}

fn bench() -> Result<()> {
    // 1. Analysis speed.
    let r = sc_testgen::render(&sc_testgen::scenarios::constant(
        sc_testgen::Style::Techno,
        128.0,
        64,
    ));
    let mut a = Analyzer::new(r.sample_rate, AnalyzerConfig::default());
    let mut ev = Vec::new();
    let mut worst = 0f64;
    let t = Instant::now();
    for b in r.samples.chunks(256) {
        let t1 = Instant::now();
        ev.clear();
        a.process(b, &mut ev);
        worst = worst.max(t1.elapsed().as_secs_f64());
    }
    let el = t.elapsed().as_secs_f64();
    let block_s = 256.0 / r.sample_rate as f64;
    println!(
        "analysis: {:.0}× real time, worst 256-frame block {:.0} µs ({:.1}% of its {:.2} ms budget)",
        r.duration() / el,
        worst * 1e6,
        worst / block_s * 100.0,
        block_s * 1e3
    );

    // 2. Output scheduling accuracy over UDP loopback. The receiving thread
    // is the measuring instrument: give it timing priority too.
    sc_time::set_timing_thread();
    let rx = std::net::UdpSocket::bind("127.0.0.1:0")?;
    rx.set_read_timeout(Some(Duration::from_millis(500)))?;
    let port = rx.local_addr()?.port();
    let m = sc_output::OutputManager::new(&[sc_output::OutputConfig {
        id: "b".into(),
        name: "bench".into(),
        enabled: true,
        latency_ms: 0.0,
        zero_on_disarm: true,
        kind: sc_output::OutputKind::Osc {
            host: "127.0.0.1".into(),
            port,
        },
    }]);
    std::thread::sleep(Duration::from_millis(50));
    m.arm("b", true);
    let mut errs = Vec::new();
    let mut buf = [0u8; 256];
    for _ in 0..200 {
        let due = sc_time::now_ns() + 10_000_000;
        m.send(
            "b",
            due,
            sc_output::OutMsg::Osc {
                address: "/bench".into(),
                args: vec![],
            },
        );
        rx.recv(&mut buf)?;
        errs.push((sc_time::now_ns() - due) as f64 / 1e3);
    }
    errs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "OSC scheduled send → loopback receive: median {:.0} µs, p95 {:.0} µs, p99 {:.0} µs, max {:.0} µs (n={})",
        errs[errs.len() / 2],
        errs[errs.len() * 95 / 100],
        errs[errs.len() * 99 / 100],
        errs[errs.len() - 1],
        errs.len()
    );
    Ok(())
}
