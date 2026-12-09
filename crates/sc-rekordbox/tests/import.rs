//! Import a real export.pdb (fixture from rekordbox-pdb, MIT) together with
//! synthetic ANLZ files placed where its analyze_path points.

use sc_rekordbox::{Library, anlz::build::Builder, import_export};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn stick() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sc-rb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let rb = dir.join("PIONEER/rekordbox");
    std::fs::create_dir_all(&rb).unwrap();
    std::fs::copy(fixture("one-song-export.pdb"), rb.join("export.pdb")).unwrap();
    // analyze_path in this export: /.PIONEER/USBANLZ/P011/00005719/ANLZ0000.DAT
    // place files under "PIONEER" (no dot) to exercise the fallback.
    let an = dir.join("PIONEER/USBANLZ/P011/00005719");
    std::fs::create_dir_all(&an).unwrap();
    let beats: Vec<(u16, u16, u32)> = (0..360)
        .map(|i| ((i % 4 + 1) as u16, 14600, 50 + i * 411))
        .collect();
    std::fs::write(
        an.join("ANLZ0000.DAT"),
        Builder::new()
            .beat_grid(&beats)
            .pcob(true, &[(1, 1, 10_000, 0)])
            .preview(&[3; 400])
            .finish(),
    )
    .unwrap();
    std::fs::write(
        an.join("ANLZ0000.EXT"),
        Builder::new()
            .pco2(&[(1, 1, 10_000, 0, "Vocal", [0, 255, 0])])
            .pssi(
                2,
                345,
                &[(1, 1, 0), (33, 2, 0), (97, 9, 0), (289, 10, 0)],
                true,
            )
            .finish(),
    )
    .unwrap();
    dir
}

#[test]
fn import_real_pdb_with_synthetic_anlz() {
    let dir = stick();
    let (tracks, rep) = import_export(&dir).unwrap();
    assert_eq!(rep.tracks, 1);
    assert_eq!(rep.missing_analysis, 0, "{rep:?}");
    let t = &tracks[0];
    assert_eq!(t.meta.title, "Super Smash Bros.");
    assert_eq!(t.meta.artist, "BABY GRAVY/Yung Gravy/bbno$");
    assert_eq!(t.meta.album, "Baby Gravy 3");
    assert_eq!(t.meta.key, "Em");
    assert_eq!(t.meta.duration_s, 153);
    assert_eq!(t.meta.tempo, 146.0);
    assert_eq!(t.grid.as_ref().unwrap().len(), 360);
    assert_eq!(t.cues.len(), 1);
    assert_eq!(t.cues[0].comment, "Vocal", "PCO2 preferred over PCOB");
    let kinds: Vec<&str> = t.phrases.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(kinds, ["intro", "verse1", "chorus", "outro"]);
    assert_eq!(t.phrase_at(100).unwrap().kind, "chorus");

    let mut lib = Library::default();
    assert_eq!(lib.merge(tracks.clone()), (1, 0));
    assert_eq!(lib.merge(tracks), (0, 1));
    let path = dir.join("library.json");
    lib.save(&path).unwrap();
    let back = Library::load(&path).unwrap();
    let mut probe = back.tracks[0].meta.clone();
    probe.duration_s += 1; // dbserver rounding
    let hit = back.find(&probe).unwrap();
    assert_eq!(
        hit.grid.as_ref().unwrap().bar_of(5),
        Some(2),
        "grid reindexed after load"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn bigger_export_without_analysis() {
    let (tracks, rep) = import_export(&fixture("bigger-export.pdb")).unwrap();
    assert!(rep.tracks > 1);
    assert_eq!(rep.missing_analysis, rep.tracks);
    assert!(tracks.iter().all(|t| !t.meta.title.is_empty()));
}
