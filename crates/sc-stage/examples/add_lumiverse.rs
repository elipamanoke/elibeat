//! Add a DMX Lumiverse to a Resolume Advanced Output preset.
//!
//! ```text
//! cargo run -p sc-stage --example add_lumiverse -- \
//!     kosmos.xml kosmos_licht.xml <fixture-uuid> <count> [pixels] [first-channel] [y] [lumiverse]
//! ```
//!
//! The fixture UUID must be one that exists in the Fixture Editor library of
//! the machine that will load the file; read it out of an export with
//! `dump_stage` or straight from the XML. Everything else in the preset is
//! left exactly as Arena wrote it.
//!
//! Pass the name of an existing Lumiverse as the last argument and the
//! fixtures are added to it. That is the safe way round: Arena owns the DMX
//! output device and its `idHash`, which is a runtime value, so a Lumiverse
//! created from scratch has to invent one. Without that argument the preset
//! gets a whole new Lumiverse, which only works where Arena accepts an
//! invented device identity.

use sc_stage::lumiverse::{LumiversePlan, StripLayout};
use sc_stage::model::PixelBlock;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 4 {
        eprintln!(
            "usage: add_lumiverse <in.xml> <out.xml> <fixture-uuid> <count> [pixels=1] \
             [first-channel=1] [y=0] [existing-lumiverse-name]"
        );
        std::process::exit(2);
    }
    let (input, output, uuid) = (&a[0], &a[1], a[2].clone());
    let count: usize = a[3].parse().unwrap_or(1);
    let pixels: u32 = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(1);
    let first: u32 = a.get(5).and_then(|v| v.parse().ok()).unwrap_or(1);
    let y: f64 = a.get(6).and_then(|v| v.parse().ok()).unwrap_or(0.0);

    let xml = std::fs::read_to_string(input).unwrap_or_else(|e| {
        eprintln!("{input}: {e}");
        std::process::exit(1);
    });
    // If the preset already contains that fixture, copy its pixel block: the
    // definition lives in Arena's library, and a block that contradicts it
    // crashes Arena's render thread.
    let from_file = sc_stage::AdvancedOutput::parse(&xml).ok().and_then(|ao| {
        ao.dmx_screens
            .iter()
            .flat_map(|d| d.slices.iter())
            .find(|s| s.fixture_uuid.as_deref() == Some(uuid.as_str()))
            .and_then(|s| s.pixels.clone())
    });
    let block = match from_file {
        Some(px) => {
            eprintln!(
                "fixture {uuid} found in the preset: {}x{} {}, using that",
                px.width, px.height, px.color_format
            );
            px
        }
        None => PixelBlock {
            width: pixels,
            height: 1,
            color_format: "rgb".into(),
            distribution: 170,
            gamma: 2.5,
        },
    };
    let plan = LumiversePlan::strip(
        "SYNC CORE Licht",
        uuid,
        block,
        count,
        StripLayout {
            origin_x: 0.0,
            origin_y: y,
            cell: 32.0,
            gap: 32.0,
        },
        first,
    );
    let target = a.get(7).cloned();
    let result = match target.as_deref() {
        Some(name) => plan.add_to_lumiverse(&xml, name),
        None => plan.inject(&xml),
    };
    match result {
        Ok(new) => {
            if let Err(e) = std::fs::write(output, &new) {
                eprintln!("{output}: {e}");
                std::process::exit(1);
            }
            let e = plan.extent();
            let last = plan.fixtures.last().map(|f| f.start_channel).unwrap_or(0);
            eprintln!(
                "{} fixtures, channels {}..{}, canvas area {}x{} at ({}, {}) -> {output}",
                plan.fixtures.len(),
                first,
                last + plan
                    .fixtures
                    .last()
                    .map(|f| f.pixels.channels())
                    .unwrap_or(0)
                    - 1,
                e.w,
                e.h,
                e.x,
                e.y
            );
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}
