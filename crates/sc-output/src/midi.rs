//! MIDI output ports via `midir` (ALSA sequencer, CoreMIDI, WinMM).

use midir::{MidiOutput, MidiOutputConnection};

pub fn list_ports() -> Result<Vec<String>, String> {
    let out = MidiOutput::new("SYNC CORE").map_err(|e| e.to_string())?;
    Ok(out
        .ports()
        .iter()
        .filter_map(|p| out.port_name(p).ok())
        .collect())
}

/// Open a port whose name contains `name` (case-insensitive), or create a
/// virtual port with that name (macOS/Linux) when `virtual_port` is set.
pub fn open(name: &str, virtual_port: bool) -> Result<MidiOutputConnection, String> {
    let out = MidiOutput::new("SYNC CORE").map_err(|e| e.to_string())?;
    if virtual_port {
        #[cfg(unix)]
        {
            use midir::os::unix::VirtualOutput;
            return out.create_virtual(name).map_err(|e| e.to_string());
        }
        #[cfg(not(unix))]
        return Err("virtual MIDI ports are not supported on Windows (use loopMIDI)".into());
    }
    let want = name.to_lowercase();
    let port = out
        .ports()
        .into_iter()
        .find(|p| {
            out.port_name(p)
                .map(|n| n.to_lowercase().contains(&want))
                .unwrap_or(false)
        })
        .ok_or_else(|| format!("MIDI port '{name}' not found"))?;
    out.connect(&port, "sync-core-out")
        .map_err(|e| e.to_string())
}
