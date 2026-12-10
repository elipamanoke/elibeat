//! Rebuild the Lumiverse of a preset with the generator, for comparison.
//!
//! Takes a preset that has no Lumiverse and writes the club's two 16-pixel
//! fixtures into it exactly where the hand-made one has them. The result
//! differs from the hand-made file only in ids, which makes it the sharpest
//! test of whether the generator's output is acceptable to Arena.
use sc_stage::lumiverse::{LumiversePlan, StripLayout};
use sc_stage::model::PixelBlock;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let xml = std::fs::read_to_string(&a[0]).unwrap();
    let plan = LumiversePlan::strip(
        "Lumiverse 1",
        "83d2b59141554bccb1e9632080f11aa7",
        PixelBlock {
            width: 16,
            height: 1,
            color_format: "rgb".into(),
            distribution: 170,
            gamma: 2.5,
        },
        2,
        StripLayout {
            origin_x: 0.0,
            origin_y: 1048.0,
            cell: 32.0,
            gap: 568.0,
        },
        1,
    );
    std::fs::write(&a[1], plan.inject(&xml).unwrap()).unwrap();
    eprintln!("rebuilt -> {}", a[1]);
}
