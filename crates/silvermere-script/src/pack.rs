//! Packs: folders of scripts under `scripts/packs/<name>/`, each with a `pack.toml`.
//!
//! A pack's record names belong to it: `sm.id.item('mjolnir')` in a file of the `weapons`
//! pack is `weapons:mjolnir` in `ids.lock`, so two packs can each name a record the same.
//! A file's pack is the folder it's in (see [`pack_of`]). The manifest says which script
//! API the pack needs ([`API_VERSION`]) and which other packs it depends on; [`read_packs`]
//! checks both before anything runs.
//!
//! ```toml
//! name = "armsman"
//! version = "1.2.0"
//! description = "The Armsman: tactics and maneuvers"
//! requires = ">=1"
//! depends = ["armsman-weapons"]
//! origin = "github.com/jyurkiw/silvermere-modules"   # the repository that publishes it
//!
//! [settings]                      # the pack's own settings, read with sm.settings()
//! change_rounds = 5
//! ```

use std::path::Path;

use serde::Deserialize;

/// The script API this build gives. Bumped when a hook or API call changes in a way that
/// breaks scripts written for the version before; a pack names the versions it works with
/// in `requires`.
pub const API_VERSION: u32 = 1;

/// The folder under the scripts directory that holds packs.
pub const PACKS_DIR: &str = "packs";

/// The pack a script belongs to: `packs/<name>/...` is in pack `name`; any other path
/// (a loose script) is in none.
pub fn pack_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(PACKS_DIR)?.strip_prefix('/')?;
    let (name, file) = rest.split_once('/')?;
    (!name.is_empty() && !file.is_empty()).then_some(name)
}

/// Whether `name` is a good pack name: lower-case letters, digits, `_` and `-`, starting
/// with a letter, at most 48 characters.
pub fn valid_pack_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && name.len() <= 48
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A pack's `pack.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub description: String,
    /// The script API versions the pack works with.
    pub requires: Requires,
    /// The packs it needs.
    pub depends: Vec<Depend>,
    /// The repository that publishes the pack, `host/path` (`github.com/owner/repo`), when
    /// the manifest says. Recorded only for now: packs named by their origin are designed in
    /// design/pack-namespaces.md.
    pub origin: Option<String>,
    /// `[settings]`: the pack's own settings, which its scripts read with `sm.settings()`
    /// and a sysop may change.
    pub settings: toml::Table,
}

/// A pack another one needs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Depend {
    /// By name, from the same place the pack came from.
    Name(String),
    /// By name, with where to get it.
    Source { name: String, source: String },
}

impl Depend {
    pub fn name(&self) -> &str {
        match self {
            Depend::Name(n) | Depend::Source { name: n, .. } => n,
        }
    }
}

/// `requires`: the script API versions a pack works with, `">=1"` or `">=1, <3"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requires {
    /// The lowest version, inclusive.
    pub at_least: u32,
    /// The first version it doesn't work with, if any.
    pub below: Option<u32>,
}

impl Requires {
    /// Reads `">=N"`, optionally followed by `", <M"`.
    pub fn parse(text: &str) -> Result<Requires, String> {
        let bad = || format!("requires = \"{text}\": write it like \">=1\" or \">=1, <3\"");
        let mut at_least = None;
        let mut below = None;
        for part in text.split(',').map(str::trim) {
            if let Some(n) = part.strip_prefix(">=") {
                at_least = Some(n.trim().parse::<u32>().map_err(|_| bad())?);
            } else if let Some(n) = part.strip_prefix('<') {
                below = Some(n.trim().parse::<u32>().map_err(|_| bad())?);
            } else {
                return Err(bad());
            }
        }
        let at_least = at_least.ok_or_else(bad)?;
        if below.is_some_and(|b| b <= at_least) {
            return Err(bad());
        }
        Ok(Requires { at_least, below })
    }

    /// Whether `version` is one of them.
    pub fn allows(&self, version: u32) -> bool {
        version >= self.at_least && self.below.is_none_or(|b| version < b)
    }
}

impl std::fmt::Display for Requires {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, ">={}", self.at_least)?;
        if let Some(b) = self.below {
            write!(f, ", <{b}")?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    requires: String,
    #[serde(default)]
    depends: Vec<Depend>,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    settings: toml::Table,
}

impl Manifest {
    /// Reads a `pack.toml`'s text.
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let raw: RawManifest = toml::from_str(text).map_err(|e| e.message().to_string())?;
        if !valid_pack_name(&raw.name) {
            return Err(format!(
                "name = \"{}\": a pack name is lower-case letters, digits, _ and -, starting with a letter",
                raw.name
            ));
        }
        for d in &raw.depends {
            if !valid_pack_name(d.name()) {
                return Err(format!("depends: `{}` is not a pack name", d.name()));
            }
        }
        Ok(Manifest {
            requires: Requires::parse(&raw.requires)?,
            name: raw.name,
            version: raw.version,
            description: raw.description,
            depends: raw.depends,
            origin: raw.origin,
            settings: raw.settings,
        })
    }
}

/// Reads every pack under `<dir>/packs/` and checks it can run here: each folder has a
/// `pack.toml` naming the folder, works with [`API_VERSION`], and finds the packs it
/// depends on installed. Returns the manifests by name, or every problem found. No
/// `packs` folder is no packs.
pub fn read_packs(dir: &Path) -> Result<Vec<Manifest>, Vec<String>> {
    let root = dir.join(PACKS_DIR);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(Vec::new());
    };
    let mut packs = Vec::new();
    let mut problems = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        if folder.starts_with('.') {
            continue;
        }
        let at = format!("{PACKS_DIR}/{folder}");
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            problems.push(format!("{at}: {PACKS_DIR}/ holds only pack folders"));
            continue;
        }
        names.push(folder.clone());
        let text = match std::fs::read_to_string(entry.path().join("pack.toml")) {
            Ok(t) => t,
            Err(_) => {
                problems.push(format!("{at}: no pack.toml"));
                continue;
            }
        };
        match Manifest::parse(&text) {
            Ok(m) if m.name != folder => problems.push(format!(
                "{at}/pack.toml: name = \"{}\", but the folder is `{folder}`",
                m.name
            )),
            Ok(m) => packs.push(m),
            Err(e) => problems.push(format!("{at}/pack.toml: {e}")),
        }
    }
    for m in &packs {
        if !m.requires.allows(API_VERSION) {
            problems.push(format!(
                "{PACKS_DIR}/{}: needs script API {}, and this silvermere has {API_VERSION}",
                m.name, m.requires
            ));
        }
        for d in &m.depends {
            if !names.iter().any(|n| n == d.name()) {
                problems.push(format!(
                    "{PACKS_DIR}/{}: needs pack `{}`, which isn't installed",
                    m.name,
                    d.name()
                ));
            }
        }
    }
    packs.sort_by(|a, b| a.name.cmp(&b.name));
    problems.sort();
    if problems.is_empty() {
        Ok(packs)
    } else {
        Err(problems)
    }
}

/// Each pack's `pack.toml` under `<dir>/packs/`, as a source (`packs/<name>/pack.toml`, its
/// text), so the loader has the packs' settings before any script runs
/// ([`crate::load_sources`]). Folders without one are left out ([`read_packs`] reports them).
pub fn manifest_sources(dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir.join(PACKS_DIR)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let folder = e.file_name().to_string_lossy().into_owned();
            if folder.starts_with('.') {
                return None;
            }
            let text = std::fs::read_to_string(e.path().join(MANIFEST)).ok()?;
            Some((format!("{PACKS_DIR}/{folder}/{MANIFEST}"), text))
        })
        .collect();
    out.sort();
    out
}

/// The manifest's file name.
pub const MANIFEST: &str = "pack.toml";

/// The pack whose manifest `path` is (`packs/<name>/pack.toml`), if it is one.
pub fn manifest_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(PACKS_DIR)?.strip_prefix('/')?;
    let name = rest.strip_suffix(MANIFEST)?.strip_suffix('/')?;
    (!name.is_empty() && !name.contains('/')).then_some(name)
}
