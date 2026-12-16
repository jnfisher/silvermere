//! `scripts`: the Lua scripts in `[scripts] dir`.
//!
//! `scripts check` runs every script the way `serve` does at start, definitions included,
//! without starting the server, and lists each problem. Stock names (`sm.stock`) are looked
//! up in the imported world when the database has one; without a world those lookups fail
//! and say so. New record names are written to `ids.lock` as at start.
//!
//! `scripts install`, `scripts list`, `scripts update` and `scripts remove` manage script
//! packs (see `crate::packs`); `scripts search` finds packs in the module registries.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use silvermere_db::Db;
use silvermere_script::StockNames;

use crate::config::{Config, ScriptsCfg};
use crate::script_world;

/// `scripts` subcommands.
#[derive(Debug, Subcommand)]
pub enum ScriptsCmd {
    /// Load every script and report problems, without starting the server.
    Check {
        /// The scripts folder (default: scripts.dir).
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Install a script pack and the packs it needs from a git host or an archive link,
    /// e.g. `jyurkiw/silvermere-modules:armsman`.
    Install {
        /// `[host/]owner/repo[:folder][@ref]`, or a link to a `.tar.gz`.
        source: String,
    },
    /// List the installed script packs.
    List,
    /// Search the module registries (module_registries.toml beside silvermere.toml, else
    /// jyurkiw/silvermere-modules) for packs whose name matches PATTERN; with none, list
    /// every pack in them.
    Search {
        /// Part of a pack's name, case ignored; `*` stands for any run of characters.
        pattern: Option<String>,
    },
    /// Update one installed pack, or all of them, to its newest release: shows what would
    /// change and asks first.
    Update {
        /// The pack, or `NAME@REF` for a tag, branch or commit (default: every pack).
        pack: Option<String>,
        /// Don't ask before applying.
        #[arg(long)]
        yes: bool,
    },
    /// Remove an installed pack. Refuses while characters have its classes or carry its
    /// items; its record numbers stay in ids.lock.
    Remove {
        /// The pack's name.
        pack: String,
        /// Remove it even while characters use it, or when the database can't be read.
        #[arg(long)]
        force: bool,
    },
}

/// Runs a `scripts` subcommand. `base` is the folder holding `silvermere.toml`, where
/// `module_registries.toml` is looked for.
pub fn run(cfg: &Config, action: &ScriptsCmd, base: &Path) -> anyhow::Result<ExitCode> {
    match action {
        ScriptsCmd::Check { dir } => {
            let dir = dir.clone().unwrap_or_else(|| cfg.scripts.dir.clone());
            let stock = read_stock_names(cfg);
            if stock.is_none() {
                println!("no imported world found: stock names (sm.stock) can't be checked");
            }
            Ok(check(
                &cfg.scripts,
                &dir,
                stock.unwrap_or_default(),
                &mut std::io::stdout(),
            ))
        }
        ScriptsCmd::Install { source } => {
            let stock = read_stock_names(cfg);
            if stock.is_none() {
                println!("no imported world found: stock names (sm.stock) can't be checked");
            }
            let fetcher = crate::packs::fetch::Fetcher::default();
            let mut out = std::io::stdout();
            match crate::packs::install::install(
                &cfg.scripts,
                source,
                stock.unwrap_or_default(),
                &fetcher,
                &mut out,
            ) {
                Ok(_) => Ok(ExitCode::SUCCESS),
                Err(e) => {
                    eprintln!("{e:#}");
                    Ok(ExitCode::from(1))
                }
            }
        }
        ScriptsCmd::Update { pack, yes } => {
            let which = crate::packs::update::Which::parse(pack.as_deref())?;
            let stock = read_stock_names(cfg);
            if stock.is_none() {
                println!("no imported world found: stock names (sm.stock) can't be checked");
            }
            let yes = *yes;
            let mut confirm = |out: &mut dyn std::io::Write| {
                yes || {
                    let _ = write!(out, "apply these changes? [y/N] ");
                    let _ = out.flush();
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line).is_ok()
                        && matches!(line.trim(), "y" | "Y" | "yes")
                }
            };
            match crate::packs::update::update(
                &cfg.scripts,
                &which,
                stock.unwrap_or_default(),
                &crate::packs::fetch::Fetcher::default(),
                &mut std::io::stdout(),
                &mut confirm,
            ) {
                Ok(_) => Ok(ExitCode::SUCCESS),
                Err(e) => {
                    eprintln!("{e:#}");
                    Ok(ExitCode::from(1))
                }
            }
        }
        ScriptsCmd::Remove { pack, force } => {
            let in_use = read_in_use(&cfg.database.url);
            if let Err(e) = &in_use {
                println!("the database couldn't be read: {e:#}");
            }
            let stock = read_stock_names(cfg);
            if stock.is_none() {
                println!("no imported world found: stock names (sm.stock) can't be checked");
            }
            match crate::packs::remove::remove(
                &cfg.scripts,
                pack,
                *force,
                in_use.as_ref().ok(),
                stock.unwrap_or_default(),
                &mut std::io::stdout(),
            ) {
                Ok(()) => Ok(ExitCode::SUCCESS),
                Err(e) => {
                    eprintln!("{e:#}");
                    Ok(ExitCode::from(1))
                }
            }
        }
        ScriptsCmd::Search { pattern } => {
            let registries = crate::packs::search::registries(base)?;
            let all_read = crate::packs::search::search(
                &registries,
                pattern.as_deref(),
                &cfg.scripts.packs,
                &crate::packs::fetch::Fetcher::default(),
                &mut std::io::stdout(),
            )?;
            Ok(if all_read {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        ScriptsCmd::List => {
            crate::packs::install::list(&cfg.scripts.dir, &mut std::io::stdout())?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// The stock names of the world in `database.url`, if it has one.
fn read_stock_names(cfg: &Config) -> Option<StockNames> {
    read_stock_names_at(&cfg.database.url)
}

/// The stock names of the world in the database at `url`, if it has one.
fn read_stock_names_at(url: &str) -> Option<StockNames> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    rt.block_on(async {
        // only the tables names come from: a database a newer build hasn't migrated yet
        // still reads, and nothing is written to it
        let db = Db::connect(url).await.ok()?;
        let snapshot = silvermere_engine::WorldSnapshot {
            classes: db.classes().all().await.ok()?,
            items: db.items().all().await.ok()?,
            shops: db.shops().all().await.ok()?,
            spells: db.spells().all().await.ok()?,
            text_blocks: db.text_blocks().all().await.ok()?,
            messages: db.messages().all().await.ok()?,
            rooms: db.rooms().all().await.ok()?,
            monsters: db.monsters().all().await.ok()?,
            ..Default::default()
        };
        db.close().await;
        (!snapshot.items.is_empty()).then(|| script_world::stock_names(&snapshot))
    })
}

/// The characters and bank books in the database at `url`, for `scripts remove`. Only
/// read: a database a newer build hasn't migrated yet still reads.
fn read_in_use(url: &str) -> anyhow::Result<crate::packs::remove::InUse> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let db = Db::connect(url).await?;
        let r = async {
            anyhow::Ok(crate::packs::remove::InUse {
                characters: db.characters().all().await?,
                bank_books: db
                    .bank_books()
                    .all()
                    .await?
                    .into_iter()
                    .map(|(_, b)| b)
                    .collect(),
            })
        }
        .await;
        db.close().await;
        r
    })
}

/// Runs the scripts in `dir` over `stock` and writes one line per problem, or a summary; the
/// exit code is 1 when anything failed.
pub fn check(
    scripts: &ScriptsCfg,
    dir: &Path,
    stock: StockNames,
    out: &mut impl std::io::Write,
) -> ExitCode {
    let files = match silvermere_script::script_files(dir) {
        Ok(f) => f,
        Err(e) => {
            let _ = writeln!(out, "{e}");
            return ExitCode::from(1);
        }
    };
    // packs edited since they were installed: worth knowing, not a failure
    for note in crate::packs::drift(dir) {
        let _ = writeln!(out, "warning: {note}");
    }
    match script_world::define(scripts, dir, stock) {
        Ok((defs, lock)) => {
            script_world::save_lock(dir, &lock);
            let _ = writeln!(
                out,
                "{} script{} in {} loaded: {} classes, {} items, {} shops, {} texts, {} messages, {} help topics",
                files.len(),
                if files.len() == 1 { "" } else { "s" },
                dir.display(),
                defs.classes.len(),
                defs.items.len(),
                defs.shops.len(),
                defs.texts.len(),
                defs.messages.len(),
                defs.help.len(),
            );
            let packs = silvermere_script::read_packs(dir).unwrap_or_default();
            if !packs.is_empty() {
                let list: Vec<String> = packs
                    .iter()
                    .map(|p| format!("{} {}", p.name, p.version))
                    .collect();
                let _ = writeln!(out, "packs: {}", list.join(", "));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(out, "{e:#}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use silvermere_script::Kind;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("silvermere-scripts-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run_check(dir: &Path, stock: StockNames) -> (ExitCode, String) {
        let mut out = Vec::new();
        let code = check(&ScriptsCfg::default(), dir, stock, &mut out);
        (code, String::from_utf8(out).unwrap())
    }

    fn dagger_world() -> StockNames {
        let mut s = StockNames::default();
        s.add(Kind::Item, 68, "dagger");
        s
    }

    #[test]
    fn a_good_folder_reports_what_it_defined() {
        let d = TempDir::new("good");
        std::fs::write(d.0.join("a.lua"), "x = 1").unwrap();
        std::fs::write(
            d.0.join("b.lua"),
            "sm.define.help{ words = 'Throwing', text = 'Throw things.' }",
        )
        .unwrap();
        let (code, out) = run_check(&d.0, StockNames::default());
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(out.starts_with("2 scripts in "), "{out}");
        assert!(out.contains("1 help topics"), "{out}");
    }

    #[test]
    fn a_failing_script_is_named_and_exits_1() {
        let d = TempDir::new("bad");
        std::fs::write(d.0.join("ok.lua"), "x = 1").unwrap();
        std::fs::write(d.0.join("broken.lua"), "error('nope')").unwrap();
        let (code, out) = run_check(&d.0, StockNames::default());
        assert_eq!(code, ExitCode::from(1));
        assert!(out.contains("broken.lua") && out.contains("nope"), "{out}");
    }

    fn write_pack(dir: &Path, name: &str, requires: &str, script: &str) {
        let d = dir.join("packs").join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("pack.toml"),
            format!(
                "name = \"{name}\"
version = \"0.1.0\"
requires = \"{requires}\"
"
            ),
        )
        .unwrap();
        std::fs::write(d.join("main.lua"), script).unwrap();
    }

    #[test]
    fn packs_load_with_their_own_names_and_are_listed() {
        let d = TempDir::new("packs");
        write_pack(
            &d.0,
            "weapons",
            ">=1",
            "sm.define.item{ id = 'knife', like = sm.stock.item('dagger') }",
        );
        let (code, out) = run_check(&d.0, dagger_world());
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
        assert!(out.contains("packs: weapons 0.1.0"), "{out}");
        let lock = std::fs::read_to_string(d.0.join("ids.lock")).unwrap();
        assert!(lock.contains("item weapons:knife = 9000"), "{lock}");
    }

    #[test]
    fn a_pack_needing_a_newer_api_stops_the_check() {
        let d = TempDir::new("future");
        let newer = format!(">={}", silvermere_script::API_VERSION + 1);
        write_pack(&d.0, "future", &newer, "x = 1");
        let (code, out) = run_check(&d.0, StockNames::default());
        assert_eq!(code, ExitCode::from(1));
        assert!(out.contains("packs/future: needs script API"), "{out}");
    }

    #[test]
    fn a_pack_edited_since_install_is_warned_about_but_passes() {
        let d = TempDir::new("edited");
        write_pack(&d.0, "weapons", ">=1", "x = 1");
        let files = crate::packs::archive::read_folder(&d.0.join("packs/weapons")).unwrap();
        let mut lock = crate::packs::lock::PacksLock::default();
        lock.put(crate::packs::lock::Locked {
            name: "weapons".into(),
            version: "0.1.0".into(),
            source: "https://github.com/j/c:weapons".into(),
            git_ref: "v0.1.0".into(),
            commit: None,
            kind: "github".into(),
            sha256: crate::packs::archive::checksum(&files),
        });
        lock.write(&d.0).unwrap();
        let (code, out) = run_check(&d.0, StockNames::default());
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
        assert!(!out.contains("warning"), "{out}");
        std::fs::write(d.0.join("packs/weapons/main.lua"), "x = 2").unwrap();
        let (code, out) = run_check(&d.0, StockNames::default());
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
        assert!(
            out.contains("warning: pack `weapons` was edited since it was installed"),
            "{out}"
        );
    }

    #[test]
    fn a_missing_folder_exits_1() {
        let missing = std::env::temp_dir().join("silvermere-scripts-missing-folder");
        let (code, _) = run_check(&missing, StockNames::default());
        assert_eq!(code, ExitCode::from(1));
    }

    #[test]
    fn new_names_are_written_to_the_lock_and_kept() {
        let d = TempDir::new("lock");
        std::fs::write(
            d.0.join("items.lua"),
            "sm.define.item{ id = 'knife', like = sm.stock.item('dagger') }",
        )
        .unwrap();
        let (code, out) = run_check(&d.0, dagger_world());
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
        let lock = std::fs::read_to_string(d.0.join("ids.lock")).unwrap();
        assert!(lock.contains("item knife = 9000"), "{lock}");
        // a second check keeps the number and doesn't rewrite the file
        let before = std::fs::read_to_string(d.0.join("ids.lock")).unwrap();
        std::fs::write(d.0.join("ids.lock"), &before).unwrap();
        let (code, _) = run_check(&d.0, dagger_world());
        assert_eq!(code, ExitCode::SUCCESS);
        let after = std::fs::read_to_string(d.0.join("ids.lock")).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn stock_lookups_without_a_world_say_so() {
        let d = TempDir::new("noworld");
        std::fs::write(d.0.join("a.lua"), "x = sm.stock.item('dagger')").unwrap();
        let (code, out) = run_check(&d.0, StockNames::default());
        assert_eq!(code, ExitCode::from(1));
        assert!(out.contains("is a world imported?"), "{out}");
    }

    #[test]
    fn remove_reads_characters_and_bank_books_from_the_database() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (test_db, url) = rt.block_on(async {
            let t = silvermere_db::TestDb::sqlite_temp().await.unwrap();
            let account = t
                .accounts()
                .insert(&silvermere_db::repo::accounts::Account::new(
                    "gorin",
                    "$argon2id$x",
                    jiff::Timestamp::now(),
                ))
                .await
                .unwrap();
            let mut c = silvermere_engine::player_session::clear_player();
            c.userid = "gorin".into();
            c.firstname = "Gorin".into();
            c.class = silvermere_types::ids::ClassNo(21);
            t.characters().insert(account, &c).await.unwrap();
            let url = t.url().to_string();
            (t, url)
        });
        let in_use = read_in_use(&url).unwrap();
        assert_eq!(in_use.characters.len(), 1);
        assert_eq!(in_use.characters[0].character.class.0, 21);
        assert!(in_use.bank_books.is_empty());
        rt.block_on(test_db.close());
    }

    fn blank_item(n: i32) -> silvermere_types::records::Item {
        use silvermere_types::enums::{ArmourType, Currency, ItemType, WeaponType, WornLocation};
        use silvermere_types::ids::{ClassNo, ItemNo, MessageNo, RaceNo, SpellNo, TextBlockNo};
        silvermere_types::records::Item {
            number: ItemNo(n),
            level: 0,
            limit: 0,
            name: "dagger".into(),
            desc: Default::default(),
            hiddesc: Default::default(),
            active: 0,
            weight: 0,
            item_type: ItemType::ALL[0],
            abilities: [(silvermere_types::enums::Ability::ALL[0], 0); _],
            charges: 0,
            energy: 0,
            cost: 0,
            classes: [ClassNo(0); _],
            mindmg: 0,
            maxdmg: 0,
            ac: 0,
            races: [RaceNo(0); _],
            negates: [SpellNo(0); _],
            wpntype: WeaponType::ALL[0],
            armtype: ArmourType::ALL[0],
            worn: WornLocation::ALL[0],
            accuracy: 0,
            dr: 0,
            gettable: 0,
            strreq: 0,
            cash: Default::default(),
            speed: 0,
            hitmsg: MessageNo(0),
            missmsg: MessageNo(0),
            textnum: TextBlockNo(0),
            destroymsg: MessageNo(0),
            nodrop: 0,
            currency: Currency::ALL[0],
            retain: 0,
            robable: 0,
            destroy: 0,
        }
    }

    fn blank_spell(n: i16) -> silvermere_types::records::Spell {
        use silvermere_types::enums::{
            Element, Magery, ResistMode, ResistStat, SpellTarget, SpellType,
        };
        use silvermere_types::flags::SpellFlags;
        use silvermere_types::ids::{MessageNo, SpellNo};
        silvermere_types::records::Spell {
            number: SpellNo(n),
            name: "blur".into(),
            descs: Default::default(),
            resist: 0,
            levelcap: 0,
            flags: SpellFlags::empty(),
            abilities: [(silvermere_types::enums::Ability::ALL[0], 0); _],
            energy: 0,
            level: 0,
            minval: 0,
            maxval: 0,
            spell_type: SpellType::ALL[0],
            resmode: ResistMode::ALL[0],
            diff: 0,
            durlvl: 0,
            target: SpellTarget::ALL[0],
            duration: 0,
            element: Element::ALL[0],
            resstat: ResistStat::ALL[0],
            magery: Magery::ALL[0],
            msgnum: MessageNo(0),
            mana: 0,
            maxinc: 0,
            maxlvls: 0,
            magelvl: 0,
            mininc: 0,
            minlvls: 0,
            durinc: 0,
            durlvls: 0,
            shortnm: "blur".into(),
        }
    }

    // `scripts install`, `check`, `update` and `remove` check scripts against these: a pack
    // whose new spell copies a stock one (`like = 129`) needs the world's spells in them
    #[test]
    fn the_stock_names_read_from_the_database_include_spells() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (test_db, url) = rt.block_on(async {
            let t = silvermere_db::TestDb::sqlite_temp().await.unwrap();
            t.items().insert(&blank_item(68)).await.unwrap();
            t.spells().insert(&blank_spell(129)).await.unwrap();
            let url = t.url().to_string();
            (t, url)
        });
        let stock = read_stock_names_at(&url).expect("a world");
        assert!(stock.has(Kind::Item, 68));
        assert!(stock.has(Kind::Spell, 129));
        assert_eq!(stock.lookup(Kind::Spell, "blur"), Ok(129));
        rt.block_on(test_db.close());

        let d = TempDir::new("stock-spell");
        std::fs::write(
            d.0.join("a.lua"),
            "sm.define.spell{ id = 'enchant', like = 129, name = 'enchant', short = 'ench' }",
        )
        .unwrap();
        let (code, out) = run_check(&d.0, stock);
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
    }

    // a pack that changes a stock room names the room and the monsters it spawns
    #[test]
    fn the_stock_names_read_from_the_database_include_rooms_and_monsters() {
        use silvermere_engine::world::blank::{clear_known_monster, clear_room};
        use silvermere_types::ids::{MonsterNo, RoomKey};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (test_db, url) = rt.block_on(async {
            let t = silvermere_db::TestDb::sqlite_temp().await.unwrap();
            t.items().insert(&blank_item(68)).await.unwrap();
            t.rooms()
                .insert(&clear_room(RoomKey::new(1, 2150)))
                .await
                .unwrap();
            t.monsters()
                .insert(&clear_known_monster(MonsterNo(404)))
                .await
                .unwrap();
            let url = t.url().to_string();
            (t, url)
        });
        let stock = read_stock_names_at(&url).expect("a world");
        assert!(stock.has_room(1, 2150));
        assert!(!stock.has_room(2, 2150));
        assert!(stock.has_monster(404));
        rt.block_on(test_db.close());

        let d = TempDir::new("stock-room");
        std::fs::write(
            d.0.join("a.lua"),
            "sm.define.room{ change = { map = 1, room = 2150 }, genmonster = 404 }",
        )
        .unwrap();
        let (code, out) = run_check(&d.0, stock);
        assert_eq!(code, ExitCode::SUCCESS, "{out}");
    }

    #[test]
    fn the_start_defines_nothing_when_scripts_are_off() {
        let cfg = ScriptsCfg::default();
        let snapshot = silvermere_engine::WorldSnapshot::default();
        assert!(script_world::prepare(&cfg, &snapshot).unwrap().is_none());
    }
}
