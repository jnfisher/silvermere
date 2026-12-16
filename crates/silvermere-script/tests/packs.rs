//! Packs: the manifest, the checks before a pack runs, and pack-scoped names in `ids.lock`.

use std::path::{Path, PathBuf};

use silvermere_script::define::{StockNames, install};
use silvermere_script::ids::{scoped, valid_lock_name};
use silvermere_script::pack::{Depend, Requires, pack_of, valid_pack_name};
use silvermere_script::{API_VERSION, IdLock, Kind, Manifest, load_sources, read_packs};

use crate::support::{rng, vm};

#[test]
fn a_files_pack_is_its_folder_under_packs() {
    assert_eq!(pack_of("packs/armsman/armsman.lua"), Some("armsman"));
    assert_eq!(pack_of("packs/armsman/lib/tables.lua"), Some("armsman"));
    assert_eq!(pack_of("armsman.lua"), None);
    assert_eq!(pack_of("classes/packs/x/a.lua"), None);
    assert_eq!(pack_of("packs/loose.lua"), None);
    assert_eq!(pack_of("packsx/a/b.lua"), None);
}

#[test]
fn pack_names_allow_hyphens_and_lock_names_take_a_pack() {
    assert!(valid_pack_name("armsman-weapons"));
    assert!(!valid_pack_name("Armsman"));
    assert!(!valid_pack_name("-x"));
    assert!(valid_lock_name("armsman-weapons:throwing_axe"));
    assert!(valid_lock_name("throwing_axe"));
    assert!(!valid_lock_name("armsman:throwing-axe"));
    assert!(!valid_lock_name("a:b:c"));
    assert_eq!(scoped(Some("weapons"), "mjolnir"), "weapons:mjolnir");
    assert_eq!(
        scoped(Some("armsman"), "weapons:mjolnir"),
        "weapons:mjolnir"
    );
    assert_eq!(scoped(None, "mjolnir"), "mjolnir");
}

#[test]
fn requires_reads_a_range() {
    let r = Requires::parse(">=1").unwrap();
    assert!(r.allows(1) && r.allows(7) && !r.allows(0));
    let r = Requires::parse(">=2, <4").unwrap();
    assert!(!r.allows(1) && r.allows(2) && r.allows(3) && !r.allows(4));
    assert_eq!(r.to_string(), ">=2, <4");
    for bad in ["1", "=1", ">=x", "<3", ">=3, <3", ""] {
        assert!(Requires::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_manifest_reads_and_refuses_what_it_should() {
    let m = Manifest::parse(
        r#"
        name = "armsman"
        version = "1.2.0"
        description = "tactics"
        requires = ">=1"
        depends = ["armsman-weapons", { name = "extra", source = "jyurkiw/x:extra@v1" }]
        "#,
    )
    .unwrap();
    assert_eq!(m.name, "armsman");
    assert_eq!(m.depends[0], Depend::Name("armsman-weapons".into()));
    assert_eq!(m.depends[1].name(), "extra");
    assert_eq!(m.origin, None);
    // description, depends and origin may be left out
    assert!(Manifest::parse("name = \"a\"\nversion = \"1\"\nrequires = \">=1\"").is_ok());
    // every silvermere-modules pack names its origin
    let m = Manifest::parse(
        "name = \"a\"\nversion = \"1\"\nrequires = \">=1\"\norigin = \"github.com/jyurkiw/silvermere-modules\"",
    )
    .unwrap();
    assert_eq!(
        m.origin.as_deref(),
        Some("github.com/jyurkiw/silvermere-modules")
    );
    for (text, why) in [
        ("version = \"1\"\nrequires = \">=1\"", "name"),
        (
            "name = \"A\"\nversion = \"1\"\nrequires = \">=1\"",
            "pack name",
        ),
        (
            "name = \"a\"\nversion = \"1\"\nrequires = \"1\"",
            "requires",
        ),
        (
            "name = \"a\"\nversion = \"1\"\nrequires = \">=1\"\ncolour = 3",
            "colour",
        ),
    ] {
        let e = Manifest::parse(text).unwrap_err();
        assert!(e.contains(why), "{text}: {e}");
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sm-packs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("packs")).unwrap();
        TempDir(dir)
    }

    fn pack(&self, folder: &str, manifest: Option<&str>) -> &Self {
        let d = self.0.join("packs").join(folder);
        std::fs::create_dir_all(&d).unwrap();
        if let Some(m) = manifest {
            std::fs::write(d.join("pack.toml"), m).unwrap();
        }
        self
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn manifest(name: &str, requires: &str, depends: &str) -> String {
    format!(
        "name = \"{name}\"\nversion = \"0.1.0\"\nrequires = \"{requires}\"\ndepends = [{depends}]\n"
    )
}

#[test]
fn installed_packs_are_read_in_order() {
    let d = TempDir::new("good");
    d.pack("weapons", Some(&manifest("weapons", ">=1", "")))
        .pack("armsman", Some(&manifest("armsman", ">=1", "\"weapons\"")));
    let packs = read_packs(d.path()).unwrap();
    let names: Vec<&str> = packs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["armsman", "weapons"]);
    // no packs folder at all is no packs
    let none = std::env::temp_dir().join("sm-packs-none-here");
    assert_eq!(read_packs(&none).unwrap(), vec![]);
}

#[test]
fn a_pack_that_cant_run_here_is_refused_with_why() {
    let d = TempDir::new("bad");
    let newer = format!(">={}", API_VERSION + 1);
    d.pack("future", Some(&manifest("future", &newer, "")))
        .pack("lonely", Some(&manifest("lonely", ">=1", "\"missing\"")))
        .pack("bare", None)
        .pack("renamed", Some(&manifest("other", ">=1", "")));
    std::fs::write(d.path().join("packs/stray.lua"), "x = 1").unwrap();
    let problems = read_packs(d.path()).unwrap_err().join("\n");
    assert!(
        problems.contains("packs/future: needs script API"),
        "{problems}"
    );
    assert!(
        problems.contains("needs pack `missing`, which isn't installed"),
        "{problems}"
    );
    assert!(problems.contains("packs/bare: no pack.toml"), "{problems}");
    assert!(
        problems.contains("name = \"other\", but the folder is `renamed`"),
        "{problems}"
    );
    assert!(
        problems.contains("packs/stray.lua: packs/ holds only pack folders"),
        "{problems}"
    );
}

/// Loads `sources` with the definitions installed over `lock`, and returns the lock after.
fn names_after(lock: IdLock, sources: &[(&str, &str)]) -> IdLock {
    let vm = vm();
    let col = install(vm.lua(), lock, StockNames::default()).unwrap();
    let sources: Vec<(String, String)> = sources
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    load_sources(&vm, &sources, &mut rng()).unwrap();
    col.finish().unwrap().1
}

/// A text block named `name` (text blocks need no stock record to start from).
fn text(name: &str) -> String {
    format!("sm.define.text{{ id = '{name}', text = 'x' }} ")
}

#[test]
fn a_packs_names_are_its_own() {
    let lock = names_after(
        IdLock::default(),
        &[
            ("loose.lua", &text("gate")),
            (
                "packs/armsman/a.lua",
                &(text("gate") + "sm.id.text('gate')"),
            ),
            ("packs/weapons/w.lua", &text("gate")),
        ],
    );
    let gate = |name: &str| lock.get(Kind::Text, name);
    assert!(gate("gate").is_some());
    assert!(gate("armsman:gate").is_some());
    assert!(gate("weapons:gate").is_some());
    assert_ne!(gate("armsman:gate"), gate("weapons:gate"));
    assert_eq!(lock.entries().count(), 3);
}

#[test]
fn a_pack_names_another_packs_record_in_full() {
    let lock = names_after(
        IdLock::default(),
        &[
            (
                "packs/armsman/a.lua",
                "result_a = sm.id.text('weapons:mjolnir')",
            ),
            ("packs/weapons/w.lua", &text("mjolnir")),
        ],
    );
    assert!(lock.get(Kind::Text, "weapons:mjolnir").is_some());
    assert_eq!(lock.entries().count(), 1);
}

/// The pack comes from the function that calls `sm.id`, so a hook that names a record long
/// after its file loaded still gets its own pack.
#[test]
fn a_name_given_at_run_time_is_scoped_by_the_calling_file() {
    let vm = vm();
    let col = install(vm.lua(), IdLock::default(), StockNames::default()).unwrap();
    load_sources(
        &vm,
        &[(
            "packs/armsman/a.lua".to_string(),
            text("spear") + "function later() return sm.id.text('spear') end",
        )],
        &mut rng(),
    )
    .unwrap();
    let later: silvermere_script::mlua::Function = vm.lua().globals().get("later").unwrap();
    let n: i64 = later.call(()).unwrap();
    let lock = col.finish().unwrap().1;
    assert_eq!(lock.get(Kind::Text, "armsman:spear"), Some(n));
    assert_eq!(lock.entries().count(), 1);
}

/// A loose script moved into a pack keeps its numbers: the pack's name takes over the bare
/// one, so characters keep their class and items.
#[test]
fn a_pack_takes_over_the_bare_name_a_loose_script_had() {
    let old = IdLock::parse("text gate = 20007\ntext other = 20001\n").unwrap();
    let lock = names_after(old, &[("packs/armsman/a.lua", &text("gate"))]);
    assert_eq!(lock.get(Kind::Text, "armsman:gate"), Some(20007));
    assert_eq!(lock.get(Kind::Text, "gate"), None);
    assert_eq!(lock.get(Kind::Text, "other"), Some(20001));
    assert!(lock.changed());
    // and the lock file writes and reads the pack's names
    let again = IdLock::parse(&lock.to_text()).unwrap();
    assert_eq!(again.get(Kind::Text, "armsman:gate"), Some(20007));
}

/// A bare name a loose script still uses isn't taken over: the pack gets a number of its
/// own. A loose script asking for one a pack already took over is an error.
#[test]
fn a_bare_name_still_in_use_stays_with_the_loose_script() {
    let old = || {
        IdLock::parse(
            "text gate = 20007
",
        )
        .unwrap()
    };
    let lock = names_after(
        old(),
        &[
            ("a.lua", &text("gate")),
            ("packs/armsman/a.lua", &text("gate")),
        ],
    );
    assert_eq!(lock.get(Kind::Text, "gate"), Some(20007));
    assert_ne!(lock.get(Kind::Text, "armsman:gate"), Some(20007));

    let vm = vm();
    let _col = install(vm.lua(), old(), StockNames::default()).unwrap();
    let e = load_sources(
        &vm,
        &[
            ("packs/armsman/a.lua".to_string(), text("gate")),
            ("z.lua".to_string(), text("gate")),
        ],
        &mut rng(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("z.lua") && e.contains("took over"), "{e}");
}

const PETS_MANIFEST: &str = r#"
name = "pets"
version = "0.1.0"
requires = ">=1"

[settings]
name_max = 7
title = "Companion"
fast = true
odds = 0.5
levels = [[0, 1], [15, 2]]

[settings.bonus]
per_level_pct = 4
"#;

/// Loads `sources` and returns the VM, its lua globals readable.
fn loaded(sources: &[(&str, &str)]) -> silvermere_script::Vm {
    let vm = vm();
    let _col = install(vm.lua(), IdLock::default(), StockNames::default()).unwrap();
    let sources: Vec<(String, String)> = sources
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    load_sources(&vm, &sources, &mut rng()).unwrap();
    vm
}

#[test]
fn a_manifest_carries_its_settings() {
    let m = Manifest::parse(PETS_MANIFEST).unwrap();
    assert_eq!(m.settings["name_max"].as_integer(), Some(7));
    assert_eq!(m.settings["bonus"]["per_level_pct"].as_integer(), Some(4));
    // no settings is an empty table
    let m = Manifest::parse("name = \"a\"\nversion = \"1\"\nrequires = \">=1\"").unwrap();
    assert!(m.settings.is_empty());
}

#[test]
fn a_pack_reads_its_settings_at_load_and_at_run_time() {
    let vm = loaded(&[
        ("packs/pets/pack.toml", PETS_MANIFEST),
        (
            "packs/pets/pets.lua",
            "local s = sm.settings()
             at_load = { s.name_max, s.title, s.fast, s.odds, s.levels[2][1], s.bonus.per_level_pct }
             s.name_max = 99
             function later() return sm.settings().name_max end",
        ),
        (
            "loose.lua",
            "loose_count = 0
             for _ in pairs(sm.settings()) do loose_count = loose_count + 1 end
             others = sm.settings('pets').title",
        ),
    ]);
    let g = vm.lua().globals();
    let at_load: silvermere_script::mlua::Table = g.get("at_load").unwrap();
    assert_eq!(at_load.get::<i64>(1).unwrap(), 7);
    assert_eq!(at_load.get::<String>(2).unwrap(), "Companion");
    assert!(at_load.get::<bool>(3).unwrap());
    assert_eq!(at_load.get::<f64>(4).unwrap(), 0.5);
    assert_eq!(at_load.get::<i64>(5).unwrap(), 15);
    assert_eq!(at_load.get::<i64>(6).unwrap(), 4);
    // each call is a fresh copy: changing one changes nothing
    let later: silvermere_script::mlua::Function = g.get("later").unwrap();
    assert_eq!(later.call::<i64>(()).unwrap(), 7);
    // a loose script has none of its own, and may read a pack's by name
    assert_eq!(g.get::<i64>("loose_count").unwrap(), 0);
    assert_eq!(g.get::<String>("others").unwrap(), "Companion");
}

#[test]
fn a_bad_manifest_among_the_sources_is_a_load_error() {
    let vm = vm();
    let _col = install(vm.lua(), IdLock::default(), StockNames::default()).unwrap();
    let sources = vec![
        (
            "packs/pets/pack.toml".to_string(),
            "name = \"pets\"\nsettings = 3".to_string(),
        ),
        ("packs/pets/pets.lua".to_string(), "x = 1".to_string()),
    ];
    let e = load_sources(&vm, &sources, &mut rng()).unwrap_err();
    assert!(e.to_string().contains("packs/pets/pack.toml"), "{e}");
}

#[test]
fn the_manifests_of_a_folder_are_sources() {
    use silvermere_script::pack::{manifest_of, manifest_sources};
    assert_eq!(manifest_of("packs/pets/pack.toml"), Some("pets"));
    assert_eq!(manifest_of("packs/pets/lib/pack.toml"), None);
    assert_eq!(manifest_of("pack.toml"), None);
    let d = TempDir::new("manifests");
    d.pack("weapons", Some(&manifest("weapons", ">=1", "")))
        .pack("armsman", Some(&manifest("armsman", ">=1", "")))
        .pack("empty", None);
    let paths: Vec<String> = manifest_sources(d.path())
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(
        paths,
        ["packs/armsman/pack.toml", "packs/weapons/pack.toml"]
    );
}
