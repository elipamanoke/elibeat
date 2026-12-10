//! Print the stage map of a Resolume Advanced Output file as JSON.
//!
//! ```text
//! cargo run -p sc-stage --example dump_stage -- "~/Documents/Resolume Arena/Presets/Advanced Output/kosmos.xml"
//! ```
//!
//! Useful to see what SYNC CORE reads out of a rig, and to feed the desktop
//! app's browser simulation with real data.

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: dump_stage <AdvancedOutput.xml>");
        std::process::exit(2);
    };
    let xml = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    let ao = match sc_stage::AdvancedOutput::parse(&xml) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    let mut map = sc_stage::StageMap::from_advanced_output(&ao);
    map.apply_auto_groups();
    println!("{}", serde_json::to_string_pretty(&map).unwrap());
}
