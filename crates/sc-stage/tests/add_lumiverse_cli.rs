//! The `add_lumiverse` example is what a user runs to get a file for Arena.
//! Its default must be the path Arena 7.29.0 accepted (`add_to_lumiverse`),
//! never `inject`, which crashed Arena twice.
//!
//! `cargo test` builds the examples next to the test binaries; this test runs
//! the built one.

use std::path::PathBuf;
use std::process::Command;

fn example() -> PathBuf {
    // Where the test binary sits depends on the cargo version (`deps/` next
    // to `examples/`, or a separate build directory since cargo's build-dir
    // layout); the finished example is in `<profile>/examples/` either way,
    // so look for it in every directory above the test binary.
    let name = format!("add_lumiverse{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().unwrap();
    let p = exe
        .ancestors()
        .map(|d| d.join("examples").join(&name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| {
            panic!(
                "examples/{name} not found above {}; `cargo test -p sc-stage` builds it",
                exe.display()
            )
        });
    // A filtered run (`--test add_lumiverse_cli`) does not rebuild examples;
    // checking an old binary would prove nothing about the source.
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/add_lumiverse.rs");
    let built = std::fs::metadata(&p).unwrap().modified().unwrap();
    let edited = std::fs::metadata(&src).unwrap().modified().unwrap();
    assert!(
        built >= edited,
        "{} is older than its source; run `cargo test -p sc-stage` (unfiltered) to rebuild it",
        p.display()
    );
    p
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn out_file(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("sc-add-lumiverse-{tag}-{}.xml", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

#[test]
fn without_a_lumiverse_name_nothing_is_written() {
    let out = out_file("noname");
    let r = Command::new(example())
        .arg(fixture("kosmos_lumiverse.xml"))
        .arg(&out)
        .args(["83d2b59141554bccb1e9632080f11aa7", "1", "16", "97", "1100"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(!r.status.success(), "must refuse: {err}");
    assert!(
        !out.exists(),
        "no file for Arena without a Lumiverse to add to"
    );
    assert!(err.contains("Lumiverse"), "says what is missing: {err}");
}

#[test]
fn with_a_lumiverse_name_the_slices_are_added_to_it() {
    let out = out_file("named");
    let r = Command::new(example())
        .arg(fixture("kosmos_lumiverse.xml"))
        .arg(&out)
        .args([
            "83d2b59141554bccb1e9632080f11aa7",
            "1",
            "16",
            "97",
            "1100",
            "Lumiverse 1",
        ])
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let xml = std::fs::read_to_string(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let ao = sc_stage::AdvancedOutput::parse(&xml).unwrap();
    assert_eq!(ao.dmx_screens.len(), 1, "no second Lumiverse");
    assert_eq!(ao.dmx_screens[0].slices.len(), 3);
}
