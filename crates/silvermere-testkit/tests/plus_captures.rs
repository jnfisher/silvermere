//! The MBBS v10 MajorMUD Plus captures: each `plain.txt` is `raw_to_lines(raw.bin)` plus
//! one send marker. They are kept apart from the twelve MBBSEmu T-005 scenarios because
//! they come from the real NT host and are fidelity evidence, not a replay target. The
//! description phase ships the menu, editor and sysop-tool scenarios; later phases add
//! theirs.

use std::path::PathBuf;

use silvermere_testkit::captures::{Capture, captures_dir};

fn scenario_dirs() -> Vec<PathBuf> {
    let root = captures_dir().join("plus-v10");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("script.json").is_file())
        .collect();
    dirs.sort();
    dirs
}

#[test]
fn every_plus_capture_plain_txt_is_raw_to_lines_plus_markers() {
    let dirs = scenario_dirs();
    assert_eq!(
        dirs.len(),
        7,
        "the description-phase MBBS v10 Plus scenarios"
    );
    for dir in dirs {
        let capture = Capture::load(&dir).unwrap();
        let (lines, found) = capture.plain_without_markers();
        assert_eq!(
            lines,
            silvermere_testkit::raw_to_lines(&capture.raw),
            "{}",
            capture.name
        );
        assert_eq!(
            found,
            capture.sends().len(),
            "{}: a marker per send",
            capture.name
        );
        assert!(found > 0, "{}", capture.name);
        assert_eq!(
            capture.script["dll_sha256"], "not-applicable-mbbs-v10",
            "{}",
            capture.name
        );
        assert!(
            capture.readme.contains("MBBS v10"),
            "{}: the README names the source",
            capture.name
        );
    }
}
