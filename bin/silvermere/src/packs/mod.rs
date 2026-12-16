//! Script packs from git hosts (design/script-packs.md): naming a source, the hosts'
//! archives and APIs, unpacking safely, and `scripts/packs.lock`. The `scripts install`,
//! `scripts list`, `scripts update`, `scripts remove` and `scripts search` commands are
//! built on these.

pub mod archive;
pub mod fetch;
pub mod forge;
pub mod install;
pub mod lock;
pub mod remove;
pub mod search;
pub mod source;
pub mod update;

use std::path::Path;

/// What doesn't match `packs.lock` in the scripts folder `dir`: a pack whose files were
/// edited since it was installed, and one the lock lists with no folder. One line each;
/// none when there's no lock. Packs copied in by hand aren't in the lock and aren't named.
/// `scripts check` prints these and the server's start logs them; neither stops for them.
pub fn drift(dir: &Path) -> Vec<String> {
    let lock = match lock::PacksLock::read(dir) {
        Ok(l) => l,
        Err(e) => return vec![format!("{e:#}")],
    };
    let packs_dir = dir.join(silvermere_script::pack::PACKS_DIR);
    let mut notes = Vec::new();
    for l in &lock.packs {
        let folder = packs_dir.join(&l.name);
        if !folder.is_dir() {
            notes.push(format!(
                "pack `{}` is in {}, but its folder is missing",
                l.name,
                lock::FILE
            ));
            continue;
        }
        let same =
            archive::read_folder(&folder).is_ok_and(|files| archive::checksum(&files) == l.sha256);
        if !same {
            notes.push(format!(
                "pack `{}` was edited since it was installed (its files don't match {}); \
                 `scripts update` replaces those edits",
                l.name,
                lock::FILE
            ));
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::install::tests::Scripts;

    fn locked(name: &str, sha256: String) -> lock::Locked {
        lock::Locked {
            name: name.into(),
            version: "1.0.0".into(),
            source: format!("https://github.com/j/c:{name}"),
            git_ref: "v1.0.0".into(),
            commit: None,
            kind: "github".into(),
            sha256,
        }
    }

    #[test]
    fn edited_and_missing_packs_are_named() {
        let s = Scripts::new("drift");
        assert!(drift(&s.0).is_empty(), "no lock, nothing to say");
        let files = vec![
            ("pack.toml".to_string(), b"name = \"a\"".to_vec()),
            ("main.lua".to_string(), b"x = 1".to_vec()),
        ];
        for name in ["same", "edited"] {
            archive::write_folder(&files, &s.0.join("packs").join(name)).unwrap();
        }
        std::fs::create_dir_all(s.0.join("packs/copied")).unwrap();
        let mut lock = lock::PacksLock::default();
        for name in ["same", "edited", "gone"] {
            lock.put(locked(name, archive::checksum(&files)));
        }
        lock.write(&s.0).unwrap();
        assert!(drift(&s.0).iter().all(|n| n.contains("`gone`")));

        std::fs::write(s.0.join("packs/edited/main.lua"), "x = 2").unwrap();
        // a file a pack doesn't keep (a build leftover) isn't an edit
        std::fs::write(s.0.join("packs/same/notes.bin"), [0u8, 1]).unwrap();
        let notes = drift(&s.0);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(
            notes[0].starts_with("pack `edited` was edited since"),
            "{notes:?}"
        );
        assert!(notes[1].starts_with("pack `gone` is in packs.lock, but its folder is missing"));
    }
}
