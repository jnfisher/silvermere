//! The stock import report as one committed fixture, and that two independent imports agree.
//!
//! It is a guard, not a fix: a new count line, skip reason, patch line or asset line changes
//! `tests/import-report.txt` and fails the diff, so it is reviewed instead of appearing
//! silently. Field values are not here; the equivalence suites compare them.
//!
//! The source is the stock package ([`stock_data::dir`]), not its `.VIR` set: the package is
//! what an operator's first start imports, with `WCCUPDAT.DAT` applied and the text assets unpacked.
//! Each import gets a fresh database and a fresh assets directory, so the second one reports
//! the same `written` counts rather than `kept`.
//!
//! Regenerate with `UPDATE_STOCK_REPORT=1 cargo test -p silvermere-import --test all
//! stock_report::` and say in the change why the report moved.

use std::path::{Path, PathBuf};

use silvermere_db::{Db, TestDb};
use silvermere_import::{ImportOptions, Importer};

use crate::stock as stock_data;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stock-report-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The options the stock `silvermere import` builds: the package's directory,
/// `WCCUPDAT.DAT` applied, the assets written to the operator's `<data_dir>/assets/`
/// (`ImportCmd::options`, with `stock_package` set once the source is chosen, in `run`).
fn stock_options(assets: PathBuf) -> ImportOptions {
    let mut opts = ImportOptions::new(stock_data::dir());
    opts.assets = Some(assets);
    opts.stock_package = true;
    opts
}

/// Imports the stock package into a fresh database and a fresh assets directory.
async fn stock_report(name: &str) -> String {
    let tdb = TestDb::from_env().await.unwrap();
    let db: &Db = &tdb;
    let assets = scratch(name);
    let report = Importer::new(stock_options(assets.clone()), Some(db))
        .run()
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(&assets);
    report.to_string()
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/import-report.txt")
}

/// Fails on the first line that differs, naming the fixture and the line, rather than
/// printing both reports as two escaped strings.
fn check_report(got: &str, want: &str) {
    let got_lines: Vec<_> = got.lines().collect();
    let want_lines: Vec<_> = want.lines().collect();
    for (n, (got, want)) in got_lines.iter().zip(&want_lines).enumerate() {
        assert_eq!(got, want, "tests/import-report.txt line {} changed", n + 1);
    }
    assert_eq!(
        got_lines.len(),
        want_lines.len(),
        "tests/import-report.txt line count changed"
    );
    assert_eq!(
        got.ends_with('\n'),
        want.ends_with('\n'),
        "tests/import-report.txt final newline changed"
    );
}

#[tokio::test]
async fn stock_report_matches_the_baseline() {
    let got = stock_report("baseline").await;
    if std::env::var_os("UPDATE_STOCK_REPORT").is_some() {
        std::fs::write(fixture(), &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(fixture()).unwrap_or_else(|e| {
        panic!(
            "{}: {e}; regenerate with UPDATE_STOCK_REPORT=1",
            fixture().display()
        )
    });
    check_report(&got, &want);
}

#[tokio::test]
async fn stock_report_two_imports_agree() {
    let a = stock_report("first").await;
    let b = stock_report("second").await;
    assert_eq!(
        a, b,
        "the stock import report is not deterministic; the fixture cannot pin it"
    );
}
