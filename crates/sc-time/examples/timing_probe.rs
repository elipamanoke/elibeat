//! Measure how precisely this machine wakes threads up.
//!
//! `cargo run --release -p sc-time --example timing_probe`
//! (the same report as `sync-core timing-probe`).
fn main() {
    sc_time::probe::report();
}
