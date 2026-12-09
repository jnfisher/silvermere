//! The runtime text files unpacked into the assets directory (T-107). The inputs are the
//! stock distribution's own files (the testkit's `stock` helper: downloaded once, checked and
//! unpacked), laid out as the distribution ships them: the menu and map texts loose, the
//! description files in the five archives `WCCMISC.BAT` unpacks.

use std::path::{Path, PathBuf};

use silvermere_import::assets::{ASSET_ARCHIVES, AssetCount, LOOSE, unpack_assets};
use silvermere_import::stock::sha256_hex;

use crate::stock as stock_data;

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("assets-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A fresh directory holding the distribution's text files: the menu and map texts loose, the
/// description files in their five archives (the Btrieve files are not needed here).
fn dist(name: &str) -> PathBuf {
    let d = dir(name);
    let loose = [
        "WCCMAP01.ANS",
        "WCCMMUD.NOT",
        "WCCMMUD.RLN",
        "WCCMMSYS.NOT",
        "WCCMMSYS.REL",
        "WCCMMPLS.MSG",
    ];
    for f in loose.iter().chain(ASSET_ARCHIVES) {
        std::fs::copy(stock_data::file(f), d.join(f)).unwrap();
    }
    d
}

fn count<'a>(counts: &'a [AssetCount], source: &str) -> &'a AssetCount {
    counts.iter().find(|c| c.source == source).unwrap()
}

#[test]
fn stock_assets_unpacked() {
    let from = dist("stock");
    let dest = dir("stock-out");
    let counts = unpack_assets(&from, &dest, false, false).unwrap();
    for c in &counts {
        println!("{}", c.line(false));
    }
    let hse = count(&counts, "WCCHSE.ZIP");
    assert_eq!((hse.files, hse.written, hse.kept), (47, 47, 0));
    for (zip, n) in [
        ("WCCEMB.ZIP", 10),
        ("WCCBAN.ZIP", 10),
        ("WCCSTA.ZIP", 14),
        ("WCCSTO.ZIP", 7),
    ] {
        assert_eq!(count(&counts, zip).written, n, "{zip}");
    }
    // WCCMAP01.ANS, WCCMMUD.NOT, WCCMMUD.RLN, WCCMMSYS.NOT, WCCMMSYS.REL and the add-on's
    // WCCMMPLS.MSG
    assert_eq!(count(&counts, LOOSE).written, 6);
    // the add-on's message file as the stock package ships it; its other files stay out
    assert_eq!(
        sha256_hex(&std::fs::read(dest.join("WCCMMPLS.MSG")).unwrap()),
        "7b722b6472cd8d5d1570d54d2e681dc8bd083a3131bdd8146a055349b48f728d"
    );
    assert!(!dest.join("WCCMMPLS.DLL").exists());

    // the bytes as shipped
    for (name, sha) in [
        (
            "WCC85015.HSE",
            "3d35d98be298f9d2395f38a6f778c6d617ac3fb0cbab244b66d99b88ef17e8c8",
        ),
        (
            "WCC90415.HSE",
            "ffada301366b08d12f4092557125c5180e994e6b893eeee5651ba418b9616002",
        ),
        (
            "WCCMAP01.ANS",
            "b17c6be41be4940d163338111fd720a198f04041acec5d0fd0ab21359182b455",
        ),
    ] {
        assert_eq!(
            sha256_hex(&std::fs::read(dest.join(name)).unwrap()),
            sha,
            "{name}"
        );
    }
    for name in [
        "WCCMMUD.RLN",
        "WCCMMSYS.REL",
        "WCCMMSYS.NOT",
        "WCCMMUD.NOT",
        "WCCYEL.BAN",
    ] {
        assert!(dest.join(name).is_file(), "{name}");
    }

    // a second run keeps every file; a dry run writes nothing
    let again = unpack_assets(&from, &dest, false, false).unwrap();
    assert!(again.iter().all(|c| c.written == 0 && c.kept == c.files));
    assert!(
        again[0]
            .line(false)
            .ends_with("(already there; --overwrite-assets replaces them)")
    );
    let empty = dir("dry");
    let dry = unpack_assets(&from, &empty, false, true).unwrap();
    assert_eq!(count(&dry, "WCCHSE.ZIP").written, 47);
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
}

/// Names match in any case; an existing file is kept, or replaced under its own name.
#[test]
fn existing_files_kept_or_overwritten() {
    let from = dist("case");
    let dest = dir("case-out");
    std::fs::write(dest.join("wccmap01.ans"), b"mine").unwrap();
    let counts = unpack_assets(&from, &dest, false, false).unwrap();
    assert_eq!(count(&counts, LOOSE).kept, 1);
    assert_eq!(std::fs::read(dest.join("wccmap01.ans")).unwrap(), b"mine");
    assert!(!dest.join("WCCMAP01.ANS").exists());

    unpack_assets(&from, &dest, true, false).unwrap();
    assert_ne!(std::fs::read(dest.join("wccmap01.ans")).unwrap(), b"mine");
    assert!(!dest.join("WCCMAP01.ANS").exists());
}

/// A running BBS's own (possibly edited) description file wins over the archive's copy.
#[test]
fn loose_file_wins_over_archive() {
    let from = dist("loose");
    std::fs::write(from.join("wcc85015.hse"), b"Custom House\r\n").unwrap();
    let dest = dir("loose-out");
    let counts = unpack_assets(&from, &dest, false, false).unwrap();
    assert_eq!(count(&counts, "WCCHSE.ZIP").written, 46);
    assert_eq!(count(&counts, LOOSE).written, 7);
    assert_eq!(
        std::fs::read(dest.join("WCC85015.HSE")).unwrap(),
        b"Custom House\r\n"
    );
}

/// A broken archive is an error naming it.
#[test]
fn broken_archive_refused() {
    let from = dir("broken");
    std::fs::write(from.join("WCCHSE.ZIP"), b"not a zip").unwrap();
    let err = unpack_assets(&from, &dir("broken-out"), false, false).unwrap_err();
    assert!(
        err.to_string()
            .starts_with("WCCHSE.ZIP: not a readable zip archive"),
        "{err}"
    );
}

/// The cached package is the pinned file, and the testkit's unpacked copy of the assets is
/// what the import writes, plus the add-on's message file the testkit leaves out.
#[test]
fn stock_package_is_the_pinned_file() {
    let bytes = std::fs::read(stock_data::zip()).unwrap();
    assert!(silvermere_import::stock::verify(&bytes));
    assert_eq!(stock_data::SHA256, silvermere_import::stock::SHA256);

    let dest = dir("pinned-out");
    unpack_assets(&stock_data::dir(), &dest, false, false).unwrap();
    let mut written: Vec<_> = std::fs::read_dir(&dest)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    written.sort();
    let mut helper: Vec<_> = std::fs::read_dir(stock_data::assets_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    helper.push("WCCMMPLS.MSG".into());
    helper.sort();
    assert_eq!(written.len(), 98);
    assert_eq!(written, helper);
    for n in &written {
        let want = if n.to_string_lossy() == "WCCMMPLS.MSG" {
            stock_data::file("WCCMMPLS.MSG")
        } else {
            stock_data::assets_dir().join(n)
        };
        assert_eq!(
            std::fs::read(dest.join(n)).unwrap(),
            std::fs::read(want).unwrap(),
            "{n:?}"
        );
    }
}

/// T-138: a realm's own `WCCMMUD.DLL` of another build (a Worldgroup realm keeps its 32-bit
/// module under that name, beside a lower-case `WCCMMUD.msg`): the import writes every other
/// asset and skips the screens with a warning naming the key; only the stock package's own
/// DLL makes a mismatch an error.
#[test]
fn a_realm_dll_of_another_build_skips_only_the_screens() {
    use silvermere_import::assets::{AssetError, unpack_assets_checked};
    use silvermere_import::dll_text::{DLL_NAME, DllTextError, OUTPUT_NAME, rows};
    let from = dist("other-dll");
    let mut dll = std::fs::read(stock_data::file(DLL_NAME)).unwrap();
    let first = rows().unwrap().remove(0);
    let silvermere_import::dll_text::Part::Dll { offset, .. } = first
        .parts
        .iter()
        .copied()
        .find(|p| matches!(p, silvermere_import::dll_text::Part::Dll { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    dll[offset] ^= 0x20;
    std::fs::write(from.join(DLL_NAME), &dll).unwrap();
    for name in ["WCCMMHLP.MSG", "WCCTEXT.MSG"] {
        std::fs::write(
            from.join(name),
            std::fs::read(stock_data::file(name)).unwrap(),
        )
        .unwrap();
    }
    std::fs::write(
        from.join("WCCMMUD.msg"),
        std::fs::read(stock_data::file("WCCMMUD.MSG")).unwrap(),
    )
    .unwrap();

    let dest = dir("other-dll-out");
    let counts = unpack_assets(&from, &dest, false, false).unwrap();
    let skipped = count(&counts, DLL_NAME);
    assert_eq!((skipped.files, skipped.written), (0, 0));
    let line = skipped.line(false);
    assert!(
        line.contains(first.key) && line.contains("skipped"),
        "{line}"
    );
    assert!(!dest.join(OUTPUT_NAME).exists());
    // everything else is written, the three message files too
    assert_eq!(count(&counts, "WCCHSE.ZIP").written, 47);
    assert_eq!(count(&counts, LOOSE).written, 9);
    for name in ["WCCMMUD.MSG", "WCCMMHLP.MSG", "WCCTEXT.MSG", "WCCMAP01.ANS"] {
        assert!(dest.join(name).is_file(), "{name}");
    }

    // the stock package's own DLL must match
    let strict = unpack_assets_checked(&from, &dir("other-dll-strict"), false, false, true);
    match strict {
        Err(AssetError::DllText(DllTextError::Mismatch { key, .. })) => assert_eq!(key, first.key),
        other => panic!("{other:?}"),
    }
}

/// A one-member ZIP with `data` stored uncompressed: the importer only reads, so a stored
/// entry needs no compressor.
fn stored_zip(name: &str, data: &[u8]) -> Vec<u8> {
    use silvermere_import::zip::crc32;

    let mut out = Vec::new();
    let name = name.as_bytes();
    let crc = crc32(data);
    let local = 30 + name.len() as u32 + data.len() as u32;
    // local file header
    out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // stored
    out.extend_from_slice(&0u16.to_le_bytes()); // time
    out.extend_from_slice(&0u16.to_le_bytes()); // date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    // central directory
    out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // version made by
    out.extend_from_slice(&20u16.to_le_bytes()); // version needed
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&0u16.to_le_bytes()); // stored
    out.extend_from_slice(&0u16.to_le_bytes()); // time
    out.extend_from_slice(&0u16.to_le_bytes()); // date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // extra
    out.extend_from_slice(&0u16.to_le_bytes()); // comment
    out.extend_from_slice(&0u16.to_le_bytes()); // disk start
    out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
    out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
    out.extend_from_slice(&0u32.to_le_bytes()); // local offset
    out.extend_from_slice(name);
    // end of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // central directory's disk
    out.extend_from_slice(&1u16.to_le_bytes()); // entries on this disk
    out.extend_from_slice(&1u16.to_le_bytes()); // total entries
    out.extend_from_slice(&(46 + name.len() as u32).to_le_bytes()); // directory size
    out.extend_from_slice(&local.to_le_bytes()); // directory start
    out.extend_from_slice(&0u16.to_le_bytes()); // comment
    out
}

/// MajorMUD Plus's message file: the stock distribution ships it loose, so a plain import
/// writes it (and nothing else of the add-on); `--plus` overrides that copy from a directory
/// or a zip.
#[test]
fn plus_text_comes_with_the_assets_and_can_be_overridden() {
    use silvermere_import::assets::{AssetError, PLUS_TEXT_FILE, copy_plus_text};
    use silvermere_import::zip::Archive;

    // a loose copy is installed by the asset pass; the add-on's other files are not
    let from = dir("plus-from");
    std::fs::write(from.join("wccmmpls.msg"), b"MAINMENU {x} T\r\n").unwrap();
    std::fs::write(from.join("WCCMMPLS.DLL"), b"binary").unwrap();
    let plain = dir("plus-plain");
    let counts = unpack_assets(&from, &plain, false, false).unwrap();
    assert_eq!(
        std::fs::read(plain.join(PLUS_TEXT_FILE)).unwrap(),
        b"MAINMENU {x} T\r\n"
    );
    assert!(!plain.join("WCCMMPLS.DLL").exists());
    assert_eq!(count(&counts, LOOSE).written, 1);

    // --plus replaces the copy the assets brought, from a directory or the stock zip
    let dest = dir("plus-out");
    std::fs::write(dest.join(PLUS_TEXT_FILE), b"old copy").unwrap();
    let written = copy_plus_text(&from, &dest).unwrap();
    assert_eq!(written, dest.join(PLUS_TEXT_FILE));
    assert_eq!(
        std::fs::read(dest.join(PLUS_TEXT_FILE)).unwrap(),
        b"MAINMENU {x} T\r\n"
    );

    // a realm's own copy keeps its spelling: the override writes over it instead of
    // leaving two names that differ only in case
    let lower = dir("plus-lower");
    std::fs::write(lower.join("wccmmpls.msg"), b"old copy").unwrap();
    let written = copy_plus_text(&from, &lower).unwrap();
    assert_eq!(written, lower.join("wccmmpls.msg"));
    assert_eq!(
        std::fs::read(lower.join("wccmmpls.msg")).unwrap(),
        b"MAINMENU {x} T\r\n"
    );
    // one file, under the spelling it already had (a case-insensitive filesystem would
    // make `exists()` on the upper-case name true either way)
    let names: Vec<_> = std::fs::read_dir(&lower)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].to_string_lossy(), "wccmmpls.msg");

    // the same file from a zip, matched in any case
    let zip = stock_data::zip();
    let bytes = std::fs::read(&zip).unwrap();
    let archive = Archive::new("package.zip", &bytes).unwrap();
    let member = archive
        .entries()
        .iter()
        .find(|e| !e.is_dir() && e.file_name().eq_ignore_ascii_case(PLUS_TEXT_FILE))
        .unwrap();
    let want = archive.read(member).unwrap();
    copy_plus_text(&zip, &dest).unwrap();
    assert_eq!(std::fs::read(dest.join(PLUS_TEXT_FILE)).unwrap(), want);

    // a source without the file is an error naming it
    match copy_plus_text(&dir("plus-empty"), &dir("plus-empty-out")) {
        Err(AssetError::Missing(name)) => assert_eq!(name, PLUS_TEXT_FILE),
        other => panic!("{other:?}"),
    }
}

/// A Plus member inside one of the five nested archives is not unpacked: those archives hold
/// the description files, and only a loose `WCCMMPLS.MSG` is the add-on's text.
#[test]
fn a_nested_plus_member_is_not_unpacked() {
    let from = dir("plus-nested-from");
    let dest = dir("plus-nested-out");
    std::fs::write(
        from.join("WCCHSE.ZIP"),
        stored_zip("WCCMMPLS.MSG", b"MAINMENU {x} T\r\n"),
    )
    .unwrap();

    let counts = unpack_assets(&from, &dest, false, false).unwrap();
    assert!(!dest.join("WCCMMPLS.MSG").exists());
    assert_eq!(count(&counts, "WCCHSE.ZIP").files, 0);
    assert_eq!(count(&counts, "WCCHSE.ZIP").written, 0);
}
