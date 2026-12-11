//! SYNC CORE desktop: a thin Tauri shell around `sc-engine`.
//!
//! The engine runs on its own threads; the UI polls `status` (~20 Hz) and
//! `clock` (per animation frame) and sends `command`s. Nothing the UI does can
//! block the engine's real-time paths.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use parking_lot::Mutex;
use sc_engine::{Command, Engine, EngineConfig, EngineStatus, LogEntry};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Manager, State};

struct AppState {
    engine: Mutex<Option<Engine>>,
    config_path: PathBuf,
    /// The rig standing right now: slices read from Resolume, lamps placed by
    /// hand, groups and the room. Edited in the Stage tab, saved as a profile.
    stage: Mutex<sc_stage::StageMap>,
    /// Where stage profiles are kept, one JSON file per profile.
    profile_dir: PathBuf,
    /// The user's documents folder, searched for Resolume's own files.
    documents: Option<PathBuf>,
    /// Message monitor. Kept here, not in the engine, so an OSC listener keeps
    /// running when the engine restarts with a new configuration.
    monitor: Arc<sc_engine::Monitor>,
}

type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct ClockReply {
    snapshot: sc_types::ClockSnapshot,
    now_ns: i64,
}

#[tauri::command]
fn clock(st: State<AppState>) -> R<ClockReply> {
    let g = st.engine.lock();
    let e = g.as_ref().ok_or("engine not running")?;
    Ok(ClockReply {
        snapshot: e.snapshot(),
        now_ns: sc_time::now_ns(),
    })
}

#[tauri::command]
fn status(st: State<AppState>) -> R<Option<EngineStatus>> {
    Ok(st.engine.lock().as_ref().and_then(|e| e.status()))
}

#[tauri::command]
fn command(st: State<AppState>, cmd: Command) -> R<()> {
    st.engine
        .lock()
        .as_ref()
        .ok_or("engine not running")?
        .command(cmd);
    Ok(())
}

#[tauri::command]
fn log_since(st: State<AppState>, after: u64) -> R<Vec<LogEntry>> {
    Ok(st
        .engine
        .lock()
        .as_ref()
        .map(|e| e.log.since(after))
        .unwrap_or_default())
}

#[tauri::command]
fn get_config(st: State<AppState>) -> R<EngineConfig> {
    Ok(st
        .engine
        .lock()
        .as_ref()
        .map(|e| e.config().clone())
        .unwrap_or_default())
}

/// Validate, restart the engine with `config` (outputs come up DISARMED) and persist it.
#[tauri::command]
fn apply_config(st: State<AppState>, config: EngineConfig) -> R<()> {
    config.validate().map_err(err)?;
    let mut g = st.engine.lock();
    if let Some(old) = g.take() {
        old.shutdown();
    }
    *g = Some(Engine::start_with_monitor(config.clone(), st.monitor.clone()).map_err(err)?);
    if let Some(dir) = st.config_path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    config.save(&st.config_path).map_err(err)?;
    Ok(())
}

/// Full data (grid, cues, phrases, waveform) of the track on `player`.
#[tauri::command]
fn track(st: State<AppState>, player: u8) -> R<Option<sc_track::TrackData>> {
    Ok(st
        .engine
        .lock()
        .as_ref()
        .and_then(|e| e.track(player))
        .map(|t| (*t).clone()))
}

/// Import a rekordbox USB/SD export into the library (runs on a worker thread).
#[tauri::command]
async fn import_library(st: State<'_, AppState>, path: String) -> R<sc_rekordbox::ImportReport> {
    // The engine lock is held only to read the library path; the import
    // itself goes through Engine::import_library which locks the library.
    let g = st.engine.lock();
    let e = g.as_ref().ok_or("engine not running")?;
    e.import_library(std::path::Path::new(&path)).map_err(err)
}

#[tauri::command]
fn library_search(st: State<AppState>, query: String) -> R<Vec<sc_track::TrackMeta>> {
    Ok(st
        .engine
        .lock()
        .as_ref()
        .map(|e| e.library_search(&query, 200))
        .unwrap_or_default())
}

#[tauri::command]
fn library_track(st: State<AppState>, signature: String) -> R<Option<sc_track::TrackData>> {
    Ok(st
        .engine
        .lock()
        .as_ref()
        .and_then(|e| e.library_track(&signature)))
}

/// Apply a show live and persist it in the configuration file.
#[tauri::command]
fn save_show(st: State<AppState>, show: sc_show::Show) -> R<()> {
    let mut g = st.engine.lock();
    let e = g.as_mut().ok_or("engine not running")?;
    e.set_show(show).map_err(err)?;
    e.config().save(&st.config_path).map_err(err)?;
    Ok(())
}

/// Apply the step sequencers live and persist them in the configuration file.
#[tauri::command]
fn save_sequencers(st: State<AppState>, sequencers: Vec<sc_seq::Sequencer>) -> R<()> {
    let mut g = st.engine.lock();
    let e = g.as_mut().ok_or("engine not running")?;
    e.set_sequencers(sequencers).map_err(err)?;
    e.config().save(&st.config_path).map_err(err)?;
    Ok(())
}

/// Apply the controller mappings live and persist them.
#[tauri::command]
fn save_controllers(st: State<AppState>, controllers: Vec<sc_control::ControllerSetup>) -> R<()> {
    let mut g = st.engine.lock();
    let e = g.as_mut().ok_or("engine not running")?;
    e.set_controllers(controllers).map_err(err)?;
    e.config().save(&st.config_path).map_err(err)?;
    Ok(())
}

/// Ableton Link settings: applied live (no engine restart) and persisted.
#[tauri::command]
fn set_link(st: State<AppState>, link: sc_engine::link::LinkSettings) -> R<()> {
    let mut g = st.engine.lock();
    let e = g.as_mut().ok_or("engine not running")?;
    e.set_link(link).map_err(err)?;
    e.config().save(&st.config_path).map_err(err)?;
    Ok(())
}

/// Built-in controller profiles (layout, documented messages, LED addressing).
#[tauri::command]
fn controller_profiles() -> Vec<sc_control::profiles::Profile> {
    sc_control::profiles::all()
}

// ----------------------------------------------------------- monitor ----

/// Messages since `since`: sent by SYNC CORE (recorded while this is polled)
/// and OSC received on the listen port.
#[tauri::command]
fn monitor_poll(st: State<AppState>, since: u64) -> sc_engine::monitor::MonitorPage {
    st.monitor.poll(since)
}

/// Receive OSC on a UDP port, or stop with `null`.
#[tauri::command]
fn monitor_listen(st: State<AppState>, port: Option<u16>) -> R<()> {
    st.monitor.listen(port)
}

#[tauri::command]
fn monitor_clear(st: State<AppState>) {
    st.monitor.clear();
}

// ------------------------------------------------------------- stage ----
// The stage map is UI state, not engine state: it says where things are, and
// nothing here touches the real-time paths. Patterns get driven from it once
// the engine side is wired up.

/// A Resolume file worth offering in the file picker.
#[derive(Serialize)]
struct StageFile {
    name: String,
    path: String,
    /// True for `Preferences/AdvancedOutput.xml`, which Arena overwrites when
    /// it quits, so a layout read from it is only valid for this session.
    live: bool,
}

#[tauri::command]
fn stage_get(st: State<AppState>) -> sc_stage::StageMap {
    st.stage.lock().clone()
}

/// Replace the stage map (the UI edits placements, groups and the room).
#[tauri::command]
fn stage_set(st: State<AppState>, map: sc_stage::StageMap) -> R<()> {
    *st.stage.lock() = map;
    Ok(())
}

/// Read an Advanced Output file and rebuild the stage map from it.
///
/// The room and the lamps belong to the venue rather than to Resolume's file,
/// so they are carried over; slices come from the file and are unplaced until
/// a profile is applied or they are placed by hand.
#[tauri::command]
fn stage_load_file(st: State<AppState>, path: String) -> R<sc_stage::StageMap> {
    let xml = std::fs::read_to_string(&path).map_err(err)?;
    let ao = sc_stage::AdvancedOutput::parse(&xml).map_err(err)?;
    let mut map = sc_stage::StageMap::from_advanced_output(&ao);
    {
        let old = st.stage.lock();
        map.room = old.room;
        for e in old.elements.iter().filter(|e| e.screen_name().is_none()) {
            map.elements.push(e.clone());
        }
        for g in &old.groups {
            if map.group(&g.name).is_none() {
                map.groups.push(g.clone());
            }
        }
    }
    map.apply_auto_groups();
    *st.stage.lock() = map.clone();
    Ok(map)
}

/// Advanced Output files found in the user's documents folder, so the file
/// does not have to be hunted down by hand.
#[tauri::command]
fn stage_files(st: State<AppState>) -> Vec<StageFile> {
    let Some(docs) = st.documents.clone() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&docs) else {
        return out;
    };
    // Any "Resolume …" folder: the name carries the version, and older
    // versions keep presets under a different subfolder name.
    for dir in entries.flatten().filter(|e| {
        e.file_name()
            .to_string_lossy()
            .to_lowercase()
            .starts_with("resolume")
    }) {
        let base = dir.path();
        for sub in [
            base.join("Presets").join("Advanced Output"),
            base.join("presets").join("screensetup"),
        ] {
            if let Ok(files) = std::fs::read_dir(&sub) {
                for f in files.flatten() {
                    let p = f.path();
                    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")) {
                        out.push(StageFile {
                            name: p
                                .file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            path: p.to_string_lossy().into_owned(),
                            live: false,
                        });
                    }
                }
            }
        }
        let live = base.join("Preferences").join("AdvancedOutput.xml");
        if live.is_file() {
            out.push(StageFile {
                name: "AdvancedOutput (live)".into(),
                path: live.to_string_lossy().into_owned(),
                live: true,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[tauri::command]
fn stage_profiles(st: State<AppState>) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(files) = std::fs::read_dir(&st.profile_dir) {
        for f in files.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "json") {
                if let Some(s) = p.file_stem() {
                    out.push(s.to_string_lossy().into_owned());
                }
            }
        }
    }
    out.sort();
    out
}

/// Save the current setup under `name`, for an event series to reuse.
#[tauri::command]
fn stage_save_profile(st: State<AppState>, name: String, series: Option<String>) -> R<String> {
    let map = st.stage.lock().clone();
    let mut profile = sc_stage::StageProfile::capture(name.as_str(), &map);
    profile.series = series;
    std::fs::create_dir_all(&st.profile_dir).map_err(err)?;
    let path = st.profile_dir.join(format!("{}.json", safe_name(&name)));
    std::fs::write(&path, profile.to_json().map_err(err)?).map_err(err)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Apply a saved profile to the rig standing now. The report says what could
/// not be matched instead of leaving it to be noticed during the show.
#[tauri::command]
fn stage_load_profile(st: State<AppState>, name: String) -> R<sc_stage::ApplyReport> {
    let path = st.profile_dir.join(format!("{}.json", safe_name(&name)));
    let text = std::fs::read_to_string(&path).map_err(err)?;
    let profile = sc_stage::StageProfile::from_json(&text).map_err(err)?;
    let mut map = st.stage.lock();
    Ok(profile.apply(&mut map))
}

/// Keep profile names usable as file names without surprising the user.
fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' })
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Serialize)]
struct Devices {
    audio: Vec<sc_audio_io::DeviceInfo>,
    midi_in: Vec<String>,
    midi_out: Vec<String>,
    interfaces: Vec<String>,
}

#[tauri::command]
fn devices() -> Devices {
    Devices {
        audio: sc_audio_io::device::list_devices(),
        midi_in: sc_engine::midi_in::live::list_ports(),
        midi_out: sc_output::midi::list_ports().unwrap_or_default(),
        interfaces: sc_djlink::listener::list_interfaces()
            .into_iter()
            .map(|i| format!("{} {}/{}", i.name, i.ip, i.prefix_len))
            .collect(),
    }
}

#[tauri::command]
fn presets() -> Vec<sc_adapters::Preset> {
    sc_adapters::all_defaults()
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    tauri::Builder::default()
        .setup(|app| {
            let dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let config_path = dir.join("config.json");
            let mut cfg = match EngineConfig::load(&config_path) {
                Ok(c) => c,
                Err(_) => EngineConfig::demo(),
            };
            if cfg.library_path.is_none() {
                cfg.library_path = Some(dir.join("library.json"));
            }
            let monitor = Arc::new(sc_engine::Monitor::new(2000));
            let engine = Engine::start_with_monitor(cfg, monitor.clone()).or_else(|e| {
                eprintln!("config rejected ({e}); starting with defaults");
                Engine::start_with_monitor(EngineConfig::default(), monitor.clone())
            })?;
            app.manage(AppState {
                engine: Mutex::new(Some(engine)),
                config_path,
                stage: Mutex::new(sc_stage::StageMap::default()),
                profile_dir: dir.join("stage-profiles"),
                documents: app.path().document_dir().ok(),
                monitor,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            clock,
            status,
            command,
            log_since,
            get_config,
            apply_config,
            devices,
            presets,
            track,
            import_library,
            library_search,
            library_track,
            save_show,
            save_sequencers,
            save_controllers,
            set_link,
            controller_profiles,
            monitor_poll,
            monitor_listen,
            monitor_clear,
            stage_get,
            stage_set,
            stage_load_file,
            stage_files,
            stage_profiles,
            stage_save_profile,
            stage_load_profile
        ])
        .run(tauri::generate_context!())
        .expect("error while running SYNC CORE");
}
