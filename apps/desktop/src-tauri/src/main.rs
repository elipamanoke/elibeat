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
use tauri::{Manager, State};

struct AppState {
    engine: Mutex<Option<Engine>>,
    config_path: PathBuf,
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
    *g = Some(Engine::start(config.clone()).map_err(err)?);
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
async fn import_library(
    st: State<'_, AppState>,
    path: String,
) -> R<sc_rekordbox::ImportReport> {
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
            let engine = Engine::start(cfg).or_else(|e| {
                eprintln!("config rejected ({e}); starting with defaults");
                Engine::start(EngineConfig::default())
            })?;
            app.manage(AppState {
                engine: Mutex::new(Some(engine)),
                config_path,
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
            controller_profiles
        ])
        .run(tauri::generate_context!())
        .expect("error while running SYNC CORE");
}
