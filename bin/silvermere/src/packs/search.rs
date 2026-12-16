//! `scripts search`: finding packs in module registries.
//!
//! A registry is a git repository with packs sorted into category folders
//! (`classes/armsman/pack.toml`); other top-level folders are ignored. The registries are
//! named in `module_registries.toml` beside `silvermere.toml`, one `name = "address"` each;
//! with no such file the stock registry is searched. Each registry is read at the ref
//! `scripts install` would pick (its newest release tag, else its default branch).

use std::io::Write;
use std::path::Path;

use super::archive;
use super::fetch::Fetcher;
use super::source::{self, Source};
use crate::config::PacksCfg;

/// The file naming the registries, in the folder holding `silvermere.toml`.
pub const FILE: &str = "module_registries.toml";

/// The registry searched when there's no [`FILE`].
pub const DEFAULT_REGISTRY: (&str, &str) = (
    "silvermere-modules",
    "https://github.com/jyurkiw/silvermere-modules",
);

/// A registry's top-level folders that hold packs; any other is ignored.
pub const CATEGORIES: [&str; 9] = [
    "abilities",
    "classes",
    "items",
    "monsters",
    "quests",
    "races",
    "systems",
    "tools",
    "zones",
];

/// The registries in `<dir>/module_registries.toml`, by name in file order, or the stock
/// one when there's no file.
pub fn registries(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let path = dir.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let (name, address) = DEFAULT_REGISTRY;
            return Ok(vec![(name.into(), address.into())]);
        }
        Err(e) => anyhow::bail!("{}: {e}", path.display()),
    };
    let table: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        let msg = e.to_string();
        anyhow::anyhow!(
            "{}: {}",
            path.display(),
            crate::config::toml_syntax_error(&msg).unwrap_or(msg)
        )
    })?;
    let mut out = Vec::new();
    for (name, item) in table.iter() {
        let Some(address) = item.as_str() else {
            anyhow::bail!(
                "{}: `{name}` must be an address in quotes, like {name} = \"https://github.com/owner/repo\"",
                path.display()
            );
        };
        out.push((name.to_string(), address.to_string()));
    }
    Ok(out)
}

/// A search pattern: a case-insensitive substring in which `*` stands for any run of
/// characters.
#[derive(Debug, Clone)]
pub struct Pattern {
    /// The lower-cased pieces between the `*`s, empty ones dropped.
    pieces: Vec<String>,
}

impl Pattern {
    pub fn new(text: &str) -> Pattern {
        Pattern {
            pieces: text
                .to_lowercase()
                .split('*')
                .filter(|p| !p.is_empty())
                .map(str::to_string)
                .collect(),
        }
    }

    /// Whether `text` holds the pattern anywhere: each piece found in order, after the last.
    pub fn matches(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let mut rest = text.as_str();
        for piece in &self.pieces {
            match rest.find(piece.as_str()) {
                Some(at) => rest = &rest[at + piece.len()..],
                None => return false,
            }
        }
        true
    }
}

/// A pack found in a registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its category folder, one of [`CATEGORIES`].
    pub category: String,
    /// Its folder in the category.
    pub folder: String,
    /// Its `pack.toml`: name, version and description, or why it can't be read.
    pub manifest: Result<(String, String, String), String>,
}

/// The packs in a registry's files (paths with the archive's top folder dropped): every
/// `CATEGORY/FOLDER/pack.toml`, sorted by category and folder.
pub fn packs_in(files: &[(String, Vec<u8>)]) -> Vec<Found> {
    let mut out: Vec<Found> = files
        .iter()
        .filter_map(|(path, bytes)| {
            let mut parts = path.split('/');
            let (category, folder, file) = (parts.next()?, parts.next()?, parts.next()?);
            if parts.next().is_some() || file != "pack.toml" || !CATEGORIES.contains(&category) {
                return None;
            }
            let manifest = std::str::from_utf8(bytes)
                .map_err(|_| "pack.toml is not UTF-8".to_string())
                .and_then(silvermere_script::pack::Manifest::parse)
                .map(|m| (m.name, m.version, m.description));
            Some(Found {
                category: category.to_string(),
                folder: folder.to_string(),
                manifest,
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.category, &a.folder).cmp(&(&b.category, &b.folder)));
    out
}

/// Searches each registry for packs whose folder or `pack.toml` name matches `pattern` (every
/// pack when there's none), and writes what it finds with the source that installs each. A registry that can't be
/// read is named and skipped. Returns whether every registry was read.
pub fn search(
    registries: &[(String, String)],
    pattern: Option<&str>,
    cfg: &PacksCfg,
    fetcher: &Fetcher,
    out: &mut dyn Write,
) -> anyhow::Result<bool> {
    let pattern_m = Pattern::new(pattern.unwrap_or(""));
    let mut all_read = true;
    let mut total = 0;
    for (name, address) in registries {
        match search_one(address, &pattern_m, cfg, fetcher) {
            Ok((git_ref, found)) => {
                if found.is_empty() {
                    continue;
                }
                writeln!(out, "{name} ({address} @ {git_ref}):")?;
                for (f, install) in &found {
                    total += 1;
                    match &f.manifest {
                        Ok((pack, version, description)) => {
                            let what = if description.is_empty() {
                                String::new()
                            } else {
                                format!(": {description}")
                            };
                            writeln!(out, "  {}/{} {pack} {version}{what}", f.category, f.folder)?;
                        }
                        Err(e) => writeln!(
                            out,
                            "  {}/{} (its pack.toml can't be read: {e})",
                            f.category, f.folder
                        )?,
                    }
                    writeln!(out, "    install: silvermere scripts install {install}")?;
                }
            }
            Err(e) => {
                all_read = false;
                writeln!(
                    out,
                    "registry `{name}` ({address}) couldn't be searched: {e:#}"
                )?;
            }
        }
    }
    if total == 0 {
        match pattern {
            Some(p) => writeln!(out, "no packs match `{p}`")?,
            None => writeln!(out, "no packs found")?,
        }
    }
    Ok(all_read)
}

/// One registry's matching packs, each with its install source, and the ref read.
fn search_one(
    address: &str,
    pattern: &Pattern,
    cfg: &PacksCfg,
    fetcher: &Fetcher,
) -> anyhow::Result<(String, Vec<(Found, String)>)> {
    let repo = match source::parse(address, cfg)? {
        Source::Repo(r) if r.folder.is_none() => r,
        _ => anyhow::bail!("a registry is a repository, like https://github.com/owner/repo"),
    };
    let forge = fetcher.forge(&repo)?;
    let git_ref = fetcher.resolve_ref(&repo, forge)?;
    let bytes = fetcher.archive(&repo, forge, &git_ref)?;
    let files = archive::unpack(&bytes, None)?.files;
    let found = packs_in(&files)
        .into_iter()
        .filter(|f| {
            pattern.matches(&f.folder)
                || f.manifest
                    .as_ref()
                    .is_ok_and(|(name, ..)| pattern.matches(name))
        })
        .map(|f| {
            let install = Source::Repo(source::Repo {
                folder: Some(format!("{}/{}", f.category, f.folder)),
                ..repo.clone()
            })
            .to_string();
            (f, install)
        })
        .collect();
    Ok((git_ref, found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::archive::tests::tar_gz;
    use crate::packs::install::tests::{Scripts, host, manifest};

    #[test]
    fn a_pattern_is_a_case_blind_substring_with_stars() {
        let p = Pattern::new("arm");
        assert!(p.matches("armsman") && p.matches("Swarm") && !p.matches("ranger"));
        let p = Pattern::new("a*man");
        assert!(p.matches("armsman") && p.matches("BATMAN") && !p.matches("mana"));
        assert!(Pattern::new("*").matches("anything"));
        assert!(Pattern::new("").matches("anything"));
        assert!(!Pattern::new("x*y").matches("yx"));
    }

    #[test]
    fn no_file_means_the_stock_registry() {
        let s = Scripts::new("registries-none");
        assert_eq!(
            registries(&s.0).unwrap(),
            vec![(DEFAULT_REGISTRY.0.into(), DEFAULT_REGISTRY.1.into())]
        );
    }

    #[test]
    fn the_file_lists_registries_in_order() {
        let s = Scripts::new("registries-file");
        std::fs::write(
            s.0.join(FILE),
            "zeta = \"https://github.com/z/mods\"\nalpha = \"http://pi.lan:3000/jeff/mods\"\n",
        )
        .unwrap();
        let r = registries(&s.0).unwrap();
        assert_eq!(r[0], ("zeta".into(), "https://github.com/z/mods".into()));
        assert_eq!(r[1].0, "alpha");
        std::fs::write(s.0.join(FILE), "bad = 3\n").unwrap();
        let e = registries(&s.0).unwrap_err().to_string();
        assert!(e.contains("`bad` must be an address"), "{e}");
    }

    #[test]
    fn only_category_folders_with_a_manifest_are_packs() {
        let file = |p: &str, b: &[u8]| (p.to_string(), b.to_vec());
        let files = vec![
            file("classes/armsman/pack.toml", &manifest("armsman", "")),
            file("classes/armsman/armsman.lua", b"x = 1"),
            file("classes/notes/readme.md", b"no manifest"),
            file("docs/guide/pack.toml", &manifest("guide", "")),
            file("pack.toml", &manifest("root", "")),
            file("items/axes/deep/pack.toml", &manifest("deep", "")),
            file("items/axes/pack.toml", b"not = [toml"),
            file("races/gnome/pack.toml", &manifest("gnome", "")),
        ];
        let found = packs_in(&files);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(
            (found[0].category.as_str(), found[0].folder.as_str()),
            ("classes", "armsman")
        );
        assert_eq!(
            found[0].manifest,
            Ok(("armsman".into(), "1.2.0".into(), String::new()))
        );
        assert_eq!(found[1].folder, "axes");
        assert!(found[1].manifest.is_err());
        assert_eq!(
            (found[2].category.as_str(), found[2].folder.as_str()),
            ("races", "gnome")
        );
    }

    #[test]
    fn search_reads_each_registry_and_names_the_install_source() {
        let archive = tar_gz(
            "mods-v1.2.0",
            None,
            &[
                ("classes/armsman/pack.toml", &manifest("armsman", "")),
                ("classes/war_mage/pack.toml", &manifest("war_mage", "")),
                ("items/arms/pack.toml", &manifest("arms", "")),
                ("misc/armour/pack.toml", &manifest("armour", "")),
            ],
        );
        let h = host(vec![
            ("/api/v1/version".into(), b"{\"version\":\"1.21\"}".to_vec()),
            (
                "/api/v1/repos/jeff/mods/tags".into(),
                b"[{\"name\":\"v1.2.0\"}]".to_vec(),
            ),
            ("/jeff/mods/archive/v1.2.0.tar.gz".into(), archive),
        ]);
        let regs = vec![
            ("local".to_string(), format!("{}/jeff/mods", h.base)),
            ("gone".to_string(), format!("{}/jeff/missing", h.base)),
        ];
        let mut out = Vec::new();
        let all = search(
            &regs,
            Some("ARM*"),
            &PacksCfg::default(),
            &Fetcher::default(),
            &mut out,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(!all, "the missing registry is a failure");
        assert!(
            out.contains(&format!("local ({}/jeff/mods @ v1.2.0):", h.base)),
            "{out}"
        );
        assert!(out.contains("  classes/armsman armsman 1.2.0\n"), "{out}");
        assert!(
            out.contains(&format!(
                "    install: silvermere scripts install {}/jeff/mods:classes/armsman\n",
                h.base
            )),
            "{out}"
        );
        assert!(out.contains("  items/arms arms 1.2.0"), "{out}");
        assert!(
            !out.contains("war_mage") && !out.contains("armour"),
            "{out}"
        );
        assert!(out.contains("registry `gone`"), "{out}");

        let mut out = Vec::new();
        search(
            &regs[..1],
            Some("zzz"),
            &PacksCfg::default(),
            &Fetcher::default(),
            &mut out,
        )
        .unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "no packs match `zzz`\n");

        // no pattern lists every pack in the category folders
        let mut out = Vec::new();
        search(
            &regs[..1],
            None,
            &PacksCfg::default(),
            &Fetcher::default(),
            &mut out,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        for pack in ["classes/armsman", "classes/war_mage", "items/arms"] {
            assert!(out.contains(&format!("  {pack} ")), "{out}");
        }
        assert!(!out.contains("armour"), "{out}");
    }
}
