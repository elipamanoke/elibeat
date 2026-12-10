//! Writes the built-in profiles as JSON (used by the desktop UI's browser simulation):
//! `cargo run -p sc-control --example dump_profiles > apps/desktop/src/profiles.json`
fn main() {
    println!(
        "{}",
        serde_json::to_string(&sc_control::profiles::all()).unwrap()
    );
}
