//! The runtime text files: `--from` into `<data_dir>/assets/` (T-107).
//!
//! The engine reads a few text files by name from the assets directory
//! (`display::Assets::load_dir`, silvermere-engine): the `FILE DESCRIPTION` room files (the
//! gang houses' `WCCnnnnn.HSE`, and the emblem, banner, statue and stone files the same
//! rooms can name), the room map files (`WCCMAP01.ANS`, the MAP command), the release notes
//! `WCCMMUD.NOT` (main menu R) and the sysop menu's `WCCMMUD.RLN`, `WCCMMSYS.REL` and
//! `WCCMMSYS.NOT` (docs/sysop.md), and the game's long text (T-138): the help, the
//! creation screens and the `.MSG` text blocks from [`TEXT_FILES`], and the long screens
//! [`dll_text`](crate::dll_text) takes out of `WCCMMUD.DLL` into `DLLTEXT.TXT`. MajorMUD
//! Plus ships with the stock distribution, so its [`PLUS_TEXT_FILE`] is taken from the loose
//! files when it is there; [`copy_plus_text`] overrides it from `--plus`. The distribution
//! ships the description files packed:
//! its install step `WCCMISC.BAT` runs `pkunzip -o` on `WCCHSE.ZIP`, `WCCEMB.ZIP`,
//! `WCCBAN.ZIP`, `WCCSTA.ZIP` and `WCCSTO.ZIP` into the BBS directory, where the DLL opens
//! them by name.
//!
//! [`unpack_assets`] takes the members of those archives, then every loose file of `--from`
//! with one of [`ASSET_EXTENSIONS`] or named in [`TEXT_FILES`] (a running BBS's own copy,
//! possibly edited by the sysop, wins over the archive's), and the DLL's screens, and writes each into the assets directory. Names match in any
//! case, as on DOS; a file already there is kept unless `overwrite` is set.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::dll_text::{self, DllTextError};
use crate::zip::{Archive, ZipError};

/// The extensions of the text files the engine reads from the assets directory.
pub const ASSET_EXTENSIONS: &[&str] = &[
    "ANS", "HSE", "BAN", "EMB", "STA", "STO", "NOT", "REL", "RLN",
];

/// The message files whose text the engine reads at start-up (help, creation screens, text
/// blocks).
pub const TEXT_FILES: &[&str] = &["WCCMMUD.MSG", "WCCMMHLP.MSG", "WCCTEXT.MSG"];

/// MajorMUD Plus's message file. The stock distribution ships it, so a plain import installs
/// it; `--plus` overrides it with another copy.
pub const PLUS_TEXT_FILE: &str = "WCCMMPLS.MSG";

/// Every file the game's long text needs in the assets directory: [`TEXT_FILES`], the
/// DLL's screens and MajorMUD Plus's [`PLUS_TEXT_FILE`]. The Plus file is listed so a data
/// directory imported before the add-on existed gets it from the cached package at start-up,
/// with no command to run.
pub const TEXT_ASSETS: &[&str] = &[
    "WCCMMUD.MSG",
    "WCCMMHLP.MSG",
    "WCCTEXT.MSG",
    dll_text::OUTPUT_NAME,
    PLUS_TEXT_FILE,
];

/// The archives `WCCMISC.BAT` unpacks into the BBS directory, in its order.
pub const ASSET_ARCHIVES: &[&str] = &[
    "WCCHSE.ZIP",
    "WCCEMB.ZIP",
    "WCCBAN.ZIP",
    "WCCSTA.ZIP",
    "WCCSTO.ZIP",
];

/// What unpacking the assets can fail on.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    /// An archive could not be read.
    #[error(transparent)]
    Zip(#[from] ZipError),
    /// The DLL is not the one the long screens are taken from.
    #[error(transparent)]
    DllText(#[from] DllTextError),
    /// The package lacks a file the long text needs.
    #[error("the package has no {0}")]
    Missing(String),
    /// Reading `--from` or writing the assets directory failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The error.
        source: std::io::Error,
    },
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> AssetError + '_ {
    move |source| AssetError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// One count line: `assets [SOURCE]: N files, N written, N kept (...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetCount {
    /// An archive's name, or `text files` for the loose files of `--from`.
    pub source: String,
    /// Files taken from this source.
    pub files: u32,
    /// Files written (in a dry run, to be written).
    pub written: u32,
    /// Files already in the assets directory and kept.
    pub kept: u32,
    /// Why this source wrote nothing, when it was skipped with a warning.
    pub skipped: Option<String>,
}

/// The `source` of the loose files' count line.
pub const LOOSE: &str = "text files";

impl AssetCount {
    /// The count line; a dry run says what would be written.
    pub fn line(&self, dry_run: bool) -> String {
        let verb = if dry_run { "to write" } else { "written" };
        let mut line = format!(
            "assets [{}]: {} files, {} {verb}, {} kept",
            self.source, self.files, self.written, self.kept
        );
        if self.kept > 0 {
            line.push_str(" (already there; --overwrite-assets replaces them)");
        }
        if let Some(why) = &self.skipped {
            line.push_str(&format!("; skipped: {why}"));
        }
        line
    }
}

impl fmt::Display for AssetCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.line(false))
    }
}

fn has_asset_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ASSET_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// The regular files of `dir` by upper-case name (the first of names equal in any case).
fn files_by_name(dir: &Path) -> Result<HashMap<String, PathBuf>, AssetError> {
    let mut out = HashMap::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(io(dir)(e)),
    };
    let mut entries: Vec<_> = rd.collect::<Result<_, _>>().map_err(io(dir))?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if e.file_type().map_err(io(&e.path()))?.is_file() {
            let name = e.file_name().to_string_lossy().to_ascii_uppercase();
            out.entry(name).or_insert_with(|| e.path());
        }
    }
    Ok(out)
}

/// The files of MajorMUD Plus (`WCCMMPLS.*`) inside the description archives. The ordinary
/// archive pass leaves them alone; the loose pass takes [`PLUS_TEXT_FILE`] and nothing else.
fn is_plus_file(upper_name: &str) -> bool {
    upper_name.starts_with("WCCMMPLS.")
}

/// Unpacks the assets of `from` into `dest` (created when anything is written); with
/// `dry_run` only counts. One [`AssetCount`] per archive found, then one for the loose
/// files, then one for `WCCMMUD.DLL`. A realm's own DLL whose screens do not match the
/// table (another build) is skipped with a warning naming the key: every other asset is
/// written, and `DLLTEXT.TXT` comes from the stock package (at start-up, or as the binary
/// fills it in after the import).
pub fn unpack_assets(
    from: &Path,
    dest: &Path,
    overwrite: bool,
    dry_run: bool,
) -> Result<Vec<AssetCount>, AssetError> {
    unpack_assets_checked(from, dest, overwrite, dry_run, false)
}

/// [`unpack_assets`]; with `stock_package` (the source is the stock distribution) a DLL
/// whose screens do not match is an error naming the key.
pub fn unpack_assets_checked(
    from: &Path,
    dest: &Path,
    overwrite: bool,
    dry_run: bool,
    stock_package: bool,
) -> Result<Vec<AssetCount>, AssetError> {
    let sources = files_by_name(from)?;
    // upper-case name -> (count slot, bytes); a later source replaces an earlier one
    let mut chosen: BTreeMap<String, (usize, Vec<u8>)> = BTreeMap::new();
    let mut counts = Vec::new();
    for archive in ASSET_ARCHIVES {
        let Some(path) = sources.get(*archive) else {
            continue;
        };
        let bytes = std::fs::read(path).map_err(io(path))?;
        let zip = Archive::new(*archive, &bytes)?;
        counts.push(AssetCount {
            source: archive.to_string(),
            files: 0,
            written: 0,
            kept: 0,
            skipped: None,
        });
        for e in zip.entries().iter().filter(|e| !e.is_dir()) {
            let name = e.file_name().to_ascii_uppercase();
            if is_plus_file(&name) {
                continue;
            }
            chosen.insert(name, (counts.len() - 1, zip.read(e)?));
        }
    }
    counts.push(AssetCount {
        source: LOOSE.to_string(),
        files: 0,
        written: 0,
        kept: 0,
        skipped: None,
    });
    let loose = counts.len() - 1;
    // the stock distribution ships the add-on's message file loose, so a plain import takes
    // it; the other `WCCMMPLS.*` files are the add-on's own binaries and text
    let mut names: Vec<_> = sources
        .iter()
        .filter(|(n, _)| {
            n.as_str() == PLUS_TEXT_FILE || (has_asset_extension(n) && !is_plus_file(n))
        })
        .collect();
    names.sort();
    for (name, path) in names {
        let bytes = std::fs::read(path).map_err(io(path))?;
        chosen.insert(name.clone(), (loose, bytes));
    }
    for name in TEXT_FILES {
        if let Some(path) = sources.get(*name) {
            let bytes = std::fs::read(path).map_err(io(path))?;
            chosen.insert(name.to_string(), (loose, bytes));
        }
    }
    if let Some(path) = sources.get(dll_text::DLL_NAME) {
        let dll = std::fs::read(path).map_err(io(path))?;
        counts.push(AssetCount {
            source: dll_text::DLL_NAME.to_string(),
            files: 0,
            written: 0,
            kept: 0,
            skipped: None,
        });
        match dll_text::extract(&dll) {
            Ok(text) => {
                chosen.insert(dll_text::OUTPUT_NAME.to_string(), (counts.len() - 1, text));
            }
            Err(e) if stock_package => return Err(e.into()),
            Err(e) => {
                tracing::warn!("{e}; the long screens come from the stock package");
                counts.last_mut().expect("pushed above").skipped = Some(format!(
                    "{e}; {} comes from the stock package",
                    dll_text::OUTPUT_NAME
                ));
            }
        }
    }

    let existing = files_by_name(dest)?;
    if !dry_run
        && chosen
            .keys()
            .any(|n| overwrite || !existing.contains_key(n))
    {
        std::fs::create_dir_all(dest).map_err(io(dest))?;
    }
    for (name, (slot, bytes)) in chosen {
        let c = &mut counts[slot];
        c.files += 1;
        // an existing file keeps its own spelling, so no two names differ only in case
        let target = match existing.get(&name) {
            Some(_) if !overwrite => {
                c.kept += 1;
                continue;
            }
            Some(path) => path.clone(),
            None => dest.join(&name),
        };
        if !dry_run {
            std::fs::write(&target, bytes).map_err(io(&target))?;
        }
        c.written += 1;
    }
    Ok(counts)
}

/// Copies MajorMUD Plus's message file from `from` (a directory or zip) into `dest`, as
/// `import --plus` does, overriding the copy the distribution supplied. An existing file is
/// replaced under its own spelling, because naming the add-on is an explicit request for its
/// text and DOS names differ only in case. Returns the file written.
pub fn copy_plus_text(from: &Path, dest: &Path) -> Result<PathBuf, AssetError> {
    let bytes = if from.is_dir() {
        let files = files_by_name(from)?;
        let path = files
            .get(PLUS_TEXT_FILE)
            .ok_or_else(|| AssetError::Missing(PLUS_TEXT_FILE.to_string()))?;
        std::fs::read(path).map_err(io(path))?
    } else {
        let bytes = std::fs::read(from).map_err(io(from))?;
        let name = from
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let archive = Archive::new(&name, &bytes)?;
        let entry = archive
            .entries()
            .iter()
            .find(|e| !e.is_dir() && e.file_name().eq_ignore_ascii_case(PLUS_TEXT_FILE))
            .ok_or_else(|| AssetError::Missing(PLUS_TEXT_FILE.to_string()))?;
        archive.read(entry)?
    };
    std::fs::create_dir_all(dest).map_err(io(dest))?;
    // an existing file keeps its own spelling, so no two names differ only in case
    let existing = files_by_name(dest)?;
    let target = existing
        .get(PLUS_TEXT_FILE)
        .cloned()
        .unwrap_or_else(|| dest.join(PLUS_TEXT_FILE));
    std::fs::write(&target, bytes).map_err(io(&target))?;
    Ok(target)
}

/// The files of [`TEXT_ASSETS`] that `dest` lacks (names in any case).
pub fn missing_text_assets(dest: &Path) -> Result<Vec<&'static str>, AssetError> {
    let existing = files_by_name(dest)?;
    Ok(TEXT_ASSETS
        .iter()
        .copied()
        .filter(|n| !existing.contains_key(*n))
        .collect())
}

/// Writes the files of [`TEXT_ASSETS`] that `dest` lacks, taken from the distribution
/// package at `zip` (the cached download): the message files as they are, the screens out
/// of its DLL. Files already there are kept. Returns the names written.
pub fn text_assets_from_package(zip: &Path, dest: &Path) -> Result<Vec<&'static str>, AssetError> {
    let missing = missing_text_assets(dest)?;
    if missing.is_empty() {
        return Ok(missing);
    }
    let mut files = Vec::new();
    for name in &missing {
        files.push((*name, stock_text_asset(zip, name)?));
    }
    std::fs::create_dir_all(dest).map_err(io(dest))?;
    for (name, data) in &files {
        let target = dest.join(name);
        std::fs::write(&target, data).map_err(io(&target))?;
    }
    Ok(missing)
}

/// The stock package's version of one of [`TEXT_ASSETS`]: the message file as it is, or
/// `DLLTEXT.TXT` made from its DLL.
pub fn stock_text_asset(zip: &Path, name: &str) -> Result<Vec<u8>, AssetError> {
    let bytes = std::fs::read(zip).map_err(io(zip))?;
    let zip_name = zip
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let archive = Archive::new(zip_name, &bytes)?;
    let member = |wanted: &str| -> Result<Vec<u8>, AssetError> {
        let e = archive
            .entries()
            .iter()
            .find(|e| !e.is_dir() && e.file_name().eq_ignore_ascii_case(wanted))
            .ok_or_else(|| AssetError::Missing(wanted.to_string()))?;
        Ok(archive.read(e)?)
    };
    if name.eq_ignore_ascii_case(dll_text::OUTPUT_NAME) {
        Ok(dll_text::extract(&member(dll_text::DLL_NAME)?)?)
    } else {
        member(name)
    }
}
