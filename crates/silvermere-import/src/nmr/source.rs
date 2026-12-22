//! What a sysop hands over as a mod: one `.mdb`, a `.zip` as it was posted (one or more
//! `.mdb` files, usually with a readme), or a folder holding them.
//!
//! The packs are unpacked into a scratch folder (removed when the [`ModSource`] is dropped),
//! since the Access reader reads a file. A mod posted with several files is applied file
//! after file, in name order. Files with `undo` in the name (Lair Mod's `_Undo_ALL.mdb`,
//! Spell Mod's `SpellMod_v1.0_Undo.mdb`) put back what the others change, so they are left
//! out unless asked for by name, as is everything else when names are given.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::NmrError;
use super::modpack::ModPack;

/// The largest readme kept for the report.
pub const README_MAX: usize = 64 * 1024;

/// The most `.mdb` and readme entries an archive may declare unpacked, in total.
pub const ARCHIVE_MAX_UNPACKED: u64 = 512 * 1024 * 1024;

/// The most `.mdb` and readme entries a source archive may hold.
pub const ARCHIVE_MAX_MEMBERS: usize = 4096;

/// Why a source could not be read.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("{0}: no such file or folder")]
    Missing(String),
    #[error(
        "{0}: a RAR archive; unpack it first (7-Zip, `unar`) and give the .mdb files or their folder"
    )]
    Rar(String),
    #[error("{0}: not a Nightmare Redux .mdb, a .zip of them, or a folder of them")]
    Unknown(String),
    #[error("{0}: holds no .mdb file")]
    Empty(String),
    #[error("{from}: no file named {name:?} (it holds: {holds})")]
    NotFound {
        from: String,
        name: String,
        holds: String,
    },
    #[error("{from}: holds {count} .mdb/readme files; the limit is {limit}")]
    TooManyMembers {
        from: String,
        count: usize,
        limit: usize,
    },
    #[error("{from}: .mdb and readme files declare {bytes} bytes unpacked; the limit is {limit}")]
    UnpackedTooLarge {
        from: String,
        bytes: u64,
        limit: u64,
    },
    #[error("{0}")]
    Zip(#[from] crate::zip::ZipError),
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Nmr(#[from] NmrError),
}

/// One `.mdb` of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackFile {
    /// Its name in the source (`SpellMod_v2.1.mdb`, `Rooms/m7r1043.mdb`).
    pub name: String,
    /// Where it can be read.
    pub path: PathBuf,
}

/// A mod's files, ready to open.
#[derive(Debug)]
pub struct ModSource {
    /// What was given, for the report.
    pub name: String,
    /// The packs to apply, in order.
    pub files: Vec<PackFile>,
    /// `.mdb` files not applied: undo files, or those not named.
    pub left_out: Vec<String>,
    /// Text files beside the packs (readmes): name and text.
    pub readmes: Vec<(String, String)>,
    scratch: Option<PathBuf>,
}

impl Drop for ModSource {
    fn drop(&mut self) {
        if let Some(dir) = &self.scratch {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

static SEQ: AtomicU32 = AtomicU32::new(0);

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> SourceError + '_ {
    move |source| SourceError::Io {
        path: path.display().to_string(),
        source,
    }
}

fn is_mdb(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".mdb")
}

fn is_readme(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".txt", ".htm", ".html", ".nfo", ".md"]
        .iter()
        .any(|e| n.ends_with(e))
}

/// A Jet (Access 97 to 2003) database: `Standard Jet DB` at byte 4 (`Standard ACE DB` for
/// the 2007 format, which NMR never wrote but the reader takes).
fn is_jet(bytes: &[u8]) -> bool {
    bytes
        .get(4..19)
        .is_some_and(|m| m == b"Standard Jet DB" || m == b"Standard ACE DB")
}

fn text(bytes: &[u8]) -> String {
    let b = &bytes[..bytes.len().min(README_MAX)];
    // the readmes are DOS and Windows text: Windows-1252 at most, which Latin-1 reads well enough
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| char::from(c)).collect(),
    }
}

impl ModSource {
    /// Reads `path`: an `.mdb`, a `.zip` or a folder. `select` names the files to apply
    /// (matched by name or file name, any case); empty for all but undo files. A zip is
    /// unpacked under `scratch`.
    pub fn open(path: &Path, scratch: &Path, select: &[String]) -> Result<Self, SourceError> {
        let shown = path.display().to_string();
        if path.is_dir() {
            let mut found = Vec::new();
            walk(path, path, &mut found).map_err(io(path))?;
            let mut files = Vec::new();
            let mut readmes = Vec::new();
            for (name, p) in found {
                if is_mdb(&name) {
                    files.push(PackFile { name, path: p });
                } else if is_readme(&name) {
                    let bytes = std::fs::read(&p).map_err(io(&p))?;
                    readmes.push((name, text(&bytes)));
                }
            }
            return Self::choose(shown, files, readmes, select, None);
        }
        if !path.is_file() {
            return Err(SourceError::Missing(shown));
        }
        let bytes = std::fs::read(path).map_err(io(path))?;
        let name = path
            .file_name()
            .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
        if is_jet(&bytes) {
            // read in place: no copy
            let files = vec![PackFile {
                name,
                path: path.to_path_buf(),
            }];
            return Self::choose(shown, files, Vec::new(), select, None);
        }
        Self::from_bytes(&name, &bytes, scratch, select)
    }

    /// [`ModSource::open`] on a file's bytes (an upload): an `.mdb` or a `.zip`, written
    /// under `scratch`.
    pub fn from_bytes(
        name: &str,
        bytes: &[u8],
        scratch: &Path,
        select: &[String],
    ) -> Result<Self, SourceError> {
        let dir = scratch.join(format!(
            ".mods-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
        // from here the folder is removed with the source, or here on an error
        let guard = Self {
            name: name.to_string(),
            files: Vec::new(),
            left_out: Vec::new(),
            readmes: Vec::new(),
            scratch: Some(dir.clone()),
        };
        let mut files = Vec::new();
        let mut readmes = Vec::new();
        if is_jet(bytes) {
            let p = dir.join("0.mdb");
            std::fs::write(&p, bytes).map_err(io(&p))?;
            files.push(PackFile {
                name: name.to_string(),
                path: p,
            });
        } else if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
            let zip = crate::zip::Archive::new(name, bytes)?;
            let mut members = 0usize;
            let mut declared: u64 = 0;
            for e in zip.entries().iter().filter(|e| !e.is_dir()) {
                if is_mdb(&e.name) {
                    members += 1;
                    declared = declared.saturating_add(e.size() as u64);
                } else if is_readme(&e.name) {
                    members += 1;
                    if e.size() <= README_MAX {
                        declared = declared.saturating_add(e.size() as u64);
                    }
                }
            }
            if members > ARCHIVE_MAX_MEMBERS {
                return Err(SourceError::TooManyMembers {
                    from: name.to_string(),
                    count: members,
                    limit: ARCHIVE_MAX_MEMBERS,
                });
            }
            if declared > ARCHIVE_MAX_UNPACKED {
                return Err(SourceError::UnpackedTooLarge {
                    from: name.to_string(),
                    bytes: declared,
                    limit: ARCHIVE_MAX_UNPACKED,
                });
            }
            for (i, e) in zip.entries().iter().filter(|e| !e.is_dir()).enumerate() {
                if is_mdb(&e.name) {
                    let p = dir.join(format!("{i}.mdb"));
                    std::fs::write(&p, zip.read(e)?).map_err(io(&p))?;
                    files.push(PackFile {
                        name: e.name.replace('\\', "/"),
                        path: p,
                    });
                } else if is_readme(&e.name) && e.size() <= README_MAX {
                    readmes.push((e.name.replace('\\', "/"), text(&zip.read(e)?)));
                }
            }
        } else if bytes.starts_with(b"Rar!") {
            return Err(SourceError::Rar(name.to_string()));
        } else {
            return Err(SourceError::Unknown(name.to_string()));
        }
        let mut guard = guard;
        let scratch = guard.scratch.take();
        Self::choose(name.to_string(), files, readmes, select, scratch)
    }

    fn choose(
        name: String,
        mut files: Vec<PackFile>,
        readmes: Vec<(String, String)>,
        select: &[String],
        scratch: Option<PathBuf>,
    ) -> Result<Self, SourceError> {
        let fail = |e| {
            if let Some(d) = &scratch {
                let _ = std::fs::remove_dir_all(d);
            }
            Err(e)
        };
        if files.is_empty() {
            return fail(SourceError::Empty(name));
        }
        files.sort_by_key(|f| f.name.to_ascii_lowercase());
        let base = |n: &str| n.rsplit('/').next().unwrap_or(n).to_ascii_lowercase();
        let mut left_out = Vec::new();
        let kept = if select.is_empty() {
            let (undo, rest): (Vec<_>, Vec<_>) = files
                .into_iter()
                .partition(|f| base(&f.name).contains("undo"));
            left_out.extend(undo.into_iter().map(|f| f.name));
            rest
        } else {
            for s in select {
                let s = s.to_ascii_lowercase();
                if !files
                    .iter()
                    .any(|f| f.name.to_ascii_lowercase() == s || base(&f.name) == s)
                {
                    let holds = files
                        .iter()
                        .map(|f| f.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return fail(SourceError::NotFound {
                        from: name,
                        name: s,
                        holds,
                    });
                }
            }
            let wanted = |f: &PackFile| {
                select.iter().any(|s| {
                    let s = s.to_ascii_lowercase();
                    f.name.to_ascii_lowercase() == s || base(&f.name) == s
                })
            };
            let (keep, rest): (Vec<_>, Vec<_>) = files.into_iter().partition(wanted);
            left_out.extend(rest.into_iter().map(|f| f.name));
            keep
        };
        if kept.is_empty() {
            return fail(SourceError::Empty(name));
        }
        Ok(Self {
            name,
            files: kept,
            left_out,
            readmes,
            scratch,
        })
    }

    /// Opens every pack, in order.
    pub fn packs(&self) -> Result<Vec<ModPack>, SourceError> {
        self.files
            .iter()
            .map(|f| ModPack::open_named(&f.path, &f.name).map_err(SourceError::from))
            .collect()
    }
}

/// Every file under `dir`, with its path relative to `root` (`/`-separated).
fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, p));
        }
    }
    Ok(())
}
