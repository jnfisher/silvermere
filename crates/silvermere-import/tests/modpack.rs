//! Mod packs ([`silvermere_import::nmr::modpack`]) against the stock world.
//!
//! `fixtures/mods/` holds three mods as they were posted on mudinfo.net (the zips
//! unchanged): Spell Mod v2.1 (t=1479: spells and the monsters that cast them), the 5th
//! Weapon Trader (t=1459: a new room, NPC, items, messages and text blocks) and the Repent
//! System (t=1478: edits to stock rooms and text blocks). Each readme lists the records the
//! tests check.
//!
//! The record rebuild a pack is written over must give back every field the schema
//! carries, for every record of the stock world. `SILVERMERE_NMR_REALM` (a whole-realm NMR
//! export such as MudRev's `MudRevV11p.mdb`) adds the check that applying a realm as a
//! pack over the stock world gives the same content as importing it.

use std::path::{Path, PathBuf};

use silvermere_db::{Db, TestDb};
use silvermere_import::decode::{self, LegacyClock};
use silvermere_import::importer::{ImportOptions, Importer, read_content};
use silvermere_import::nmr::back;
use silvermere_import::nmr::modpack::{self, ModOptions, ModPack, WorldContent};

use crate::stock as stock_data;

fn stock() -> PathBuf {
    stock_data::vir_dir()
}

#[test]
fn every_stock_record_rebuilds_to_itself() {
    let c = read_content(&ImportOptions::new(stock())).unwrap();
    let clock = LegacyClock::utc_now();
    for d in &c.items {
        let x = decode::to_item(&d.record);
        assert_eq!(decode::to_item(&back::from_item(&x)), x);
    }
    for d in &c.spells {
        let x = decode::to_spell(&d.record);
        assert_eq!(decode::to_spell(&back::from_spell(&x)), x);
    }
    for d in &c.classes {
        let x = decode::to_class(&d.record);
        assert_eq!(decode::to_class(&back::from_class(&x)), x);
    }
    for d in &c.races {
        let x = decode::to_race(&d.record);
        assert_eq!(decode::to_race(&back::from_race(&x)), x);
    }
    for d in &c.messages {
        let x = decode::to_message(&d.record);
        assert_eq!(decode::to_message(&back::from_message(&x)), x);
    }
    for d in &c.actions {
        let x = decode::to_action(&d.record);
        assert_eq!(decode::to_action(&back::from_action(&x)), x);
    }
    for d in &c.shops {
        let x = decode::split_shop(&d.record).0;
        assert_eq!(decode::split_shop(&back::from_shop(&x)).0, x);
    }
    for d in &c.rooms {
        let x = decode::split_room(&d.record).0;
        assert_eq!(decode::split_room(&back::from_room(&x)).0, x);
    }
    for d in &c.monsters {
        let mut x = decode::split_monster(&d.record, &clock).unwrap().0;
        x.killed_at = 0;
        assert_eq!(
            decode::split_monster(&back::from_monster(&x), &clock)
                .unwrap()
                .0,
            x
        );
    }
}

async fn import(db: &Db, nmr: Option<&Path>) {
    let mut opts = ImportOptions::new(stock());
    opts.reset_state = true;
    opts.nmr = nmr.map(Path::to_path_buf);
    Importer::new(opts, Some(db)).run().await.expect("import");
}

/// A whole realm applied as a pack over the stock world gives the realm's content, as the
/// realm import does (but for what a pack keeps from the live world).
#[tokio::test]
async fn a_realm_applied_as_a_pack_matches_its_import() {
    let Some(realm) = std::env::var_os("SILVERMERE_NMR_REALM").map(PathBuf::from) else {
        eprintln!("SILVERMERE_NMR_REALM not set: skipped");
        return;
    };
    let (a, b) = (
        TestDb::sqlite_temp().await.unwrap(),
        TestDb::sqlite_temp().await.unwrap(),
    );
    import(&a, None).await;
    import(&b, Some(&realm)).await;
    let pack = ModPack::open(&realm).unwrap();
    let world = WorldContent::read(&a).await.unwrap();
    let plan = modpack::plan(std::slice::from_ref(&pack), &world, &ModOptions::default()).unwrap();
    print!("{}", plan.summary());
    modpack::write(&a, &plan.write, &[]).await.unwrap();
    let got = WorldContent::read(&a).await.unwrap();
    let want = WorldContent::read(&b).await.unwrap();
    assert_eq!(got.spells, want.spells);
    assert_eq!(got.classes, want.classes);
    assert_eq!(got.races, want.races);
    assert_eq!(got.messages, want.messages);
    assert_eq!(got.text_blocks.len(), want.text_blocks.len());
    assert_eq!(got.actions, want.actions);
    assert_eq!(got.items, want.items);
    assert_eq!(got.monsters, want.monsters);
    // a room or shop the stock world had keeps its live parts (floor, stock)
    let content = |r: &silvermere_types::records::Room| {
        let mut r = r.clone();
        let none = silvermere_types::records::RoomItem {
            item: silvermere_types::ids::ItemNo(0),
            uses: 0,
            count: 0,
        };
        r.items = [none; silvermere_types::sizes::NROOMITEMS];
        r.hiditems = [none; silvermere_types::sizes::NHIDITEMS];
        r.coins = Default::default();
        r.hidcoins = Default::default();
        r.monsters = Default::default();
        r.flags
            .remove(silvermere_types::flags::RoomFlags::SPECALIVE);
        (
            r.foundmask,
            r.lastkill,
            r.areacount,
            r.searchers,
            r.nummonsters,
        ) = (0, 0, 0, 0, 0);
        r.owner.clear();
        r
    };
    let rooms = |w: &WorldContent| w.rooms.iter().map(content).collect::<Vec<_>>();
    assert_eq!(rooms(&got), rooms(&want));
    let shops = |w: &WorldContent| {
        w.shops
            .iter()
            .map(|s| {
                let mut s = s.clone();
                s.stock.iter_mut().for_each(|x| x.qty = 0);
                s
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shops(&got), shops(&want));

    // and its undo gives the stock world back
    modpack::write(&a, &plan.undo.restore, &plan.undo.remove)
        .await
        .unwrap();
    assert_eq!(WorldContent::read(&a).await.unwrap(), world);
}

fn mdbs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            mdbs(&p, out);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdb")) {
            out.push(p);
        }
    }
}

/// Every pack under `SILVERMERE_MOD_DIR` reads, plans over the stock world and writes.
#[tokio::test]
async fn every_pack_in_a_folder_applies_over_stock() {
    let Some(dir) = std::env::var_os("SILVERMERE_MOD_DIR").map(PathBuf::from) else {
        eprintln!("SILVERMERE_MOD_DIR not set: skipped");
        return;
    };
    let db = TestDb::sqlite_temp().await.unwrap();
    import(&db, None).await;
    let world = WorldContent::read(&db).await.unwrap();
    let mut files = Vec::new();
    mdbs(&dir, &mut files);
    let mut failed = Vec::new();
    for f in &files {
        let shown = f.strip_prefix(&dir).unwrap_or(f).display().to_string();
        let pack = match ModPack::open(f) {
            Ok(p) => p,
            Err(e) => {
                println!("FAIL open {shown}: {e}");
                failed.push(shown);
                continue;
            }
        };
        match modpack::plan(std::slice::from_ref(&pack), &world, &ModOptions::default()) {
            Ok(plan) => {
                let sum = plan.summary().replace('\n', "; ");
                println!("ok   {shown} [{:?}]: {sum}", pack.info);
                if std::env::var_os("SILVERMERE_MOD_VERBOSE").is_some() {
                    let mut hist: std::collections::BTreeMap<String, usize> = Default::default();
                    for c in &plan.changes {
                        for f in &c.fields {
                            let name: String = f.field.split('[').next().unwrap_or("").to_string();
                            *hist.entry(format!("{}.{name}", c.table)).or_default() += 1;
                        }
                    }
                    println!("     fields: {hist:?}");
                    for c in plan.changes.iter().filter(|c| !c.fields.is_empty()).take(3) {
                        println!("     {}", c.to_string().replace('\n', "\n     "));
                    }
                }
                for w in &plan.warnings {
                    println!("     warning: {w}");
                }
                // each written over a fresh copy would be slow: write into one database and
                // undo, which must give the stock world back
                if let Err(e) = modpack::write(&db, &plan.write, &[]).await {
                    println!("FAIL write {shown}: {e}");
                    failed.push(shown.clone());
                }
                if let Err(e) = modpack::write(&db, &plan.undo.restore, &plan.undo.remove).await {
                    println!("FAIL undo {shown}: {e}");
                    failed.push(shown);
                }
            }
            Err(e) => {
                println!("FAIL plan {shown}: {e}");
                failed.push(shown);
            }
        }
    }
    assert_eq!(
        WorldContent::read(&db).await.unwrap(),
        world,
        "undo gives stock back"
    );
    assert!(failed.is_empty(), "{failed:#?}");
}

// ---------------------------------------------------------------------------------------
// The posted mods.

use silvermere_db::ContentKey;
use silvermere_import::nmr::modpack::{ChangeKind, Existing, ModPlan, ModTable};
use silvermere_import::nmr::source::{
    ARCHIVE_MAX_MEMBERS, ARCHIVE_MAX_UNPACKED, ModSource, README_MAX, SourceError,
};
use silvermere_import::zip::{self, ZipError};
use silvermere_types::ids::{ItemNo, MonsterNo, RoomKey, SpellNo};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mods")
        .join(name)
}

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("silvermere-modpack-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The stock world on the backend `SILVERMERE_DATABASE_URL` names (SQLite by default).
async fn stock_world() -> (TestDb, WorldContent) {
    let db = TestDb::from_env().await.unwrap();
    import(&db, None).await;
    let world = WorldContent::read(&db).await.unwrap();
    (db, world)
}

fn plan_of(name: &str, world: &WorldContent, opts: &ModOptions) -> (ModSource, ModPlan) {
    let src = ModSource::open(&fixture(name), &scratch(), &[]).unwrap();
    let packs = src.packs().unwrap();
    let plan = modpack::plan(&packs, world, opts).unwrap();
    (src, plan)
}

fn keys(plan: &ModPlan, table: ModTable, kind: ChangeKind) -> Vec<String> {
    plan.changes
        .iter()
        .filter(|c| c.table == table && c.kind == kind)
        .map(|c| (c.key.len(), c.key.clone()))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|(_, k)| k)
        .collect()
}

fn range(a: i32, b: i32) -> Vec<String> {
    (a..=b).map(|n| n.to_string()).collect()
}

#[tokio::test]
async fn weapon_trader_adds_its_npc_room_items_and_text() {
    let (db, world) = stock_world().await;
    let (src, plan) = plan_of("5thWeaponTrader.zip", &world, &ModOptions::default());
    assert_eq!(src.files.len(), 1);
    assert_eq!(src.files[0].name, "5thWeaponTrader/5thWeaponTrader.mdb");
    assert!(
        src.readmes
            .iter()
            .any(|(n, t)| n.ends_with("readme.txt") && t.contains("Scot"))
    );
    let info = &plan.packs[0].info;
    assert_eq!(info.nmr_version.as_deref(), Some("v1.6.1"));
    assert_eq!(info.dat_version.as_deref(), Some("v1.11p"));

    // the records its readme lists, all new to a stock world
    assert_eq!(
        keys(&plan, ModTable::Rooms, ChangeKind::Added),
        vec!["1/3464"]
    );
    assert_eq!(
        keys(&plan, ModTable::Monsters, ChangeKind::Added),
        vec!["1119"]
    );
    assert_eq!(
        keys(&plan, ModTable::Items, ChangeKind::Added),
        range(2048, 2050)
    );
    assert_eq!(
        keys(&plan, ModTable::Messages, ChangeKind::Added),
        range(4000, 4005)
    );
    let texts = keys(&plan, ModTable::TextBlocks, ChangeKind::Added);
    assert!(texts.contains(&"2300".to_string()) && texts.contains(&"2483".to_string()));
    assert!(
        texts
            .iter()
            .all(|t| (2300..=2483).contains(&t.parse::<i32>().unwrap()))
    );
    assert!(plan.changes.iter().all(|c| c.kind == ChangeKind::Added));
    assert!(plan.undo.restore.is_empty(), "nothing replaced");

    modpack::write(&db, &plan.write, &[]).await.unwrap();
    let scot = db.monsters().get(MonsterNo(1119)).await.unwrap().unwrap();
    assert_eq!(scot.name, "Scot");
    assert_eq!(scot.curalive, 0);
    for (n, want) in [
        (2048, "Token of Mercy"),
        (2049, "Token of Balance"),
        (2050, "Token of Hate"),
    ] {
        let item = db.items().get(ItemNo(n)).await.unwrap().unwrap();
        assert_eq!(item.name, want);
    }
    let room = db
        .rooms()
        .get(RoomKey::new(1, 3464))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(room.name, "Ancient Armory");
    let msg = db
        .messages()
        .get(silvermere_types::ids::MessageNo(4000))
        .await
        .unwrap()
        .unwrap();
    assert!(msg.msgs[0].contains("level 50"), "{:?}", msg.msgs);

    // the undo takes every one of them out again
    assert!(
        plan.undo
            .remove
            .contains(&ContentKey::Monster(MonsterNo(1119)))
    );
    modpack::write(&db, &plan.undo.restore, &plan.undo.remove)
        .await
        .unwrap();
    assert_eq!(WorldContent::read(&db).await.unwrap(), world);
}

#[tokio::test]
async fn spell_mod_adds_monster_copies_and_rebalances_spells() {
    let (db, world) = stock_world().await;
    let (_src, plan) = plan_of("SpellMod_v2.1.zip", &world, &ModOptions::default());
    let n = plan.counts();
    // spells 5000-5042 are the monsters' copies of the originals (its readme)
    assert_eq!(
        keys(&plan, ModTable::Spells, ChangeKind::Added),
        range(5000, 5042)
    );
    assert_eq!(n[&ModTable::Spells].updated, 172);
    assert_eq!(n[&ModTable::Monsters].updated, 110);
    assert_eq!(n[&ModTable::Monsters].added, 0);
    // the mage's detect magic becomes protective aura, and so does its scroll
    let scroll = plan
        .changes
        .iter()
        .find(|c| c.table == ModTable::Items)
        .unwrap();
    assert_eq!(scroll.kind, ChangeKind::Updated);
    assert_eq!(scroll.name, "scroll of protective aura");
    assert_eq!(scroll.fields.len(), 1);
    assert_eq!(scroll.fields[0].field, "name");

    // a monster that cast a player spell now casts its copy, nothing else of it changes
    // but what the pack's row has
    modpack::write(&db, &plan.write, &[]).await.unwrap();
    let after = WorldContent::read(&db).await.unwrap();
    let copies: Vec<i16> = after
        .spells
        .iter()
        .filter(|s| s.number.0 >= 5000)
        .map(|s| s.number.0)
        .collect();
    assert_eq!(copies.len(), 43);
    let uses_copy = |m: &silvermere_types::records::KnownMonster| {
        m.spells.iter().any(|s| s.spell.0 >= 5000)
            || m.attacks
                .iter()
                .any(|a| a.hitspell.0 >= 5000 || a.accuracy >= 5000)
    };
    assert!(after.monsters.iter().filter(|m| uses_copy(m)).count() >= 100);
    for s in &after.spells {
        if s.number.0 >= 5000 {
            assert!(!s.name.is_empty(), "spell {} has a name", s.number.0);
        }
    }

    modpack::write(&db, &plan.undo.restore, &plan.undo.remove)
        .await
        .unwrap();
    assert_eq!(WorldContent::read(&db).await.unwrap(), world);
}

#[tokio::test]
async fn skip_existing_adds_only_new_records() {
    let (_db, world) = stock_world().await;
    let opts = ModOptions {
        existing: Existing::Skip,
        only: None,
    };
    let (_src, plan) = plan_of("SpellMod_v2.1.zip", &world, &opts);
    let n = plan.counts();
    assert_eq!(n[&ModTable::Spells].added, 43);
    assert_eq!(n[&ModTable::Spells].updated, 0);
    assert_eq!(n[&ModTable::Spells].skipped, 172 + 47);
    assert_eq!(n[&ModTable::Monsters].skipped, 110);
    assert_eq!(plan.write.spells.len(), 43);
    assert!(plan.write.monsters.is_empty() && plan.write.items.is_empty());
    assert!(plan.undo.restore.is_empty());
}

#[tokio::test]
async fn only_applies_the_tables_named() {
    let (_db, world) = stock_world().await;
    let opts = ModOptions {
        existing: Existing::Update,
        only: Some([ModTable::Items, ModTable::Classes].into_iter().collect()),
    };
    let (_src, plan) = plan_of("SpellMod_v2.1.zip", &world, &opts);
    assert_eq!(
        plan.counts().keys().copied().collect::<Vec<_>>(),
        vec![ModTable::Items]
    );
    assert_eq!(plan.write.items.len(), 1);
    assert!(plan.write.spells.is_empty() && plan.write.monsters.is_empty());
    assert!(
        plan.warnings.iter().any(|w| w.contains("no classes")),
        "{:?}",
        plan.warnings
    );
}

#[tokio::test]
async fn repent_system_edits_stock_rooms_and_keeps_what_lies_in_them() {
    let (db, world) = stock_world().await;
    // play left a coin pile in the monastery entrance before the mod went in
    let key = RoomKey::new(1, 1322);
    let mut state = db.room_state().get(key).await.unwrap().unwrap();
    state.coins.gold = 77;
    db.room_state().put(&state).await.unwrap();
    let world = WorldContent::read(&db).await.unwrap_or(world);

    let (_src, plan) = plan_of("Repent_System_v1.0.zip", &world, &ModOptions::default());
    let mut rooms = keys(&plan, ModTable::Rooms, ChangeKind::Updated);
    rooms.sort();
    assert_eq!(rooms, vec!["1/1322", "1/1326", "1/1333"]);
    assert_eq!(
        keys(&plan, ModTable::Spells, ChangeKind::Added),
        range(2067, 2068)
    );
    assert_eq!(
        keys(&plan, ModTable::Messages, ChangeKind::Added),
        range(10061, 10065)
    );
    assert_eq!(
        keys(&plan, ModTable::TextBlocks, ChangeKind::Added),
        range(8232, 8234)
    );
    assert_eq!(
        keys(&plan, ModTable::TextBlocks, ChangeKind::Updated),
        range(335, 336)
    );
    // the field list names what each edit does, and never the live parts
    let entrance = plan.changes.iter().find(|c| c.key == "1/1322").unwrap();
    assert!(!entrance.fields.is_empty());
    assert!(
        entrance
            .fields
            .iter()
            .all(|f| !f.field.starts_with("coins"))
    );

    modpack::write(&db, &plan.write, &[]).await.unwrap();
    assert_eq!(
        db.room_state().get(key).await.unwrap().unwrap().coins.gold,
        77
    );
    let chapel = db
        .rooms()
        .get(RoomKey::new(1, 1326))
        .await
        .unwrap()
        .unwrap();
    let new_chapel = plan
        .write
        .rooms
        .iter()
        .find(|r| r.key == chapel.key)
        .unwrap();
    assert_eq!(chapel.name, new_chapel.name);
    assert!(db.spells().get(SpellNo(2067)).await.unwrap().is_some());

    modpack::write(&db, &plan.undo.restore, &plan.undo.remove)
        .await
        .unwrap();
    assert_eq!(WorldContent::read(&db).await.unwrap(), world);
    assert!(db.spells().get(SpellNo(2067)).await.unwrap().is_none());
}

#[tokio::test]
async fn a_second_apply_changes_nothing() {
    let (db, world) = stock_world().await;
    let (_src, plan) = plan_of("Repent_System_v1.0.zip", &world, &ModOptions::default());
    modpack::write(&db, &plan.write, &[]).await.unwrap();
    let again = WorldContent::read(&db).await.unwrap();
    let (_src, plan) = plan_of("Repent_System_v1.0.zip", &again, &ModOptions::default());
    assert!(plan.is_noop(), "{plan}");
    assert!(plan.changes.iter().all(|c| c.kind == ChangeKind::Unchanged));
}

#[test]
fn sources_say_what_they_are() {
    let dir = scratch().join("sources");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rar = dir.join("mod.rar");
    std::fs::write(&rar, b"Rar!\x1a\x07\x00junk").unwrap();
    assert!(matches!(
        ModSource::open(&rar, &dir, &[]),
        Err(SourceError::Rar(_))
    ));
    let txt = dir.join("notes.txt");
    std::fs::write(&txt, b"hello").unwrap();
    assert!(matches!(
        ModSource::open(&txt, &dir, &[]),
        Err(SourceError::Unknown(_))
    ));
    assert!(matches!(
        ModSource::open(&dir.join("gone.zip"), &dir, &[]),
        Err(SourceError::Missing(_))
    ));

    // a folder of several packs: in name order, the undo file left out unless named
    let folder = dir.join("lairs");
    std::fs::create_dir_all(&folder).unwrap();
    let mdb = ModSource::open(&fixture("Repent_System_v1.0.zip"), &dir, &[]).unwrap();
    for name in ["b_Crypt.mdb", "a_Galleon.mdb", "_Undo_ALL.mdb"] {
        std::fs::copy(&mdb.files[0].path, folder.join(name)).unwrap();
    }
    std::fs::write(folder.join("readme.txt"), b"lairs").unwrap();
    let src = ModSource::open(&folder, &dir, &[]).unwrap();
    let names: Vec<&str> = src.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["a_Galleon.mdb", "b_Crypt.mdb"]);
    assert_eq!(src.left_out, vec!["_Undo_ALL.mdb"]);
    assert_eq!(src.readmes.len(), 1);
    let src = ModSource::open(&folder, &dir, &["_undo_all.mdb".into()]).unwrap();
    assert_eq!(src.files.len(), 1);
    assert_eq!(src.left_out.len(), 2);
    assert!(matches!(
        ModSource::open(&folder, &dir, &["nope.mdb".into()]),
        Err(SourceError::NotFound { .. })
    ));

    // an upload is unpacked into scratch, which goes when the source does
    let bytes = std::fs::read(fixture("5thWeaponTrader.zip")).unwrap();
    let up = ModSource::from_bytes("5thWeaponTrader.zip", &bytes, &dir, &[]).unwrap();
    let unpacked = up.files[0].path.clone();
    assert!(unpacked.is_file());
    drop(up);
    assert!(!unpacked.exists());
    drop(mdb);
}

/// A zip of stored (method 0) entries with matching sizes and CRCs.
fn stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, data) in entries {
        let crc = zip::crc32(data);
        let offset = out.len() as u32;
        let n = name.as_bytes();
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0x0800);
        le16(&mut out, 0); // stored
        le32(&mut out, 0);
        le32(&mut out, crc);
        le32(&mut out, data.len() as u32);
        le32(&mut out, data.len() as u32);
        le16(&mut out, n.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(n);
        out.extend_from_slice(data);
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, 0x0800);
        le16(&mut central, 0);
        le32(&mut central, 0);
        le32(&mut central, crc);
        le32(&mut central, data.len() as u32);
        le32(&mut central, data.len() as u32);
        le16(&mut central, n.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, 0);
        le32(&mut central, offset);
        central.extend_from_slice(n);
    }
    let at = out.len() as u32;
    let size = central.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le32(&mut out, 0);
    le16(&mut out, entries.len() as u16);
    le16(&mut out, entries.len() as u16);
    le32(&mut out, size);
    le32(&mut out, at);
    le16(&mut out, 0);
    out
}

/// Patch the central directory's declared uncompressed size for `name`.
fn patch_central_size(zip: &mut [u8], name: &str, size: u32) {
    let eocd = zip
        .windows(4)
        .rposition(|w| w == 0x0605_4b50u32.to_le_bytes())
        .expect("EOCD");
    let count = u16::from_le_bytes([zip[eocd + 10], zip[eocd + 11]]) as usize;
    let mut at = u32::from_le_bytes(zip[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    for _ in 0..count {
        assert_eq!(&zip[at..at + 4], &0x0201_4b50u32.to_le_bytes());
        let name_len = u16::from_le_bytes([zip[at + 28], zip[at + 29]]) as usize;
        let extra_len = u16::from_le_bytes([zip[at + 30], zip[at + 31]]) as usize;
        let comment_len = u16::from_le_bytes([zip[at + 32], zip[at + 33]]) as usize;
        if &zip[at + 46..at + 46 + name_len] == name.as_bytes() {
            zip[at + 24..at + 28].copy_from_slice(&size.to_le_bytes());
            return;
        }
        at += 46 + name_len + extra_len + comment_len;
    }
    panic!("entry {name} not found");
}

fn test_dir(tag: &str) -> PathBuf {
    let d = scratch().join(tag);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn name_bytes(name: &str, data: &[u8]) -> (String, Vec<u8>) {
    (name.to_string(), data.to_vec())
}

#[test]
fn a_forged_declared_size_is_refused_before_unpacking() {
    let dir = test_dir("zip-bounds-size");
    let over = ARCHIVE_MAX_UNPACKED + 1;
    let mut zip = zip::write(&[name_bytes("bomb.mdb", b"tiny")]);
    patch_central_size(&mut zip, "bomb.mdb", u32::try_from(over).unwrap());
    let err = ModSource::from_bytes("bomb.zip", &zip, &dir, &[]).unwrap_err();
    match err {
        SourceError::UnpackedTooLarge { from, bytes, limit } => {
            assert_eq!(from, "bomb.zip");
            assert_eq!(bytes, over);
            assert_eq!(limit, ARCHIVE_MAX_UNPACKED);
        }
        other => panic!("expected the total-size error, got {other:?}"),
    }
    assert!(
        std::fs::read_dir(&dir).unwrap().next().is_none(),
        "no scratch folder should remain"
    );

    // Each entry fits under the cap, but together they exceed it.
    let mut zip = zip::write(&[name_bytes("a.mdb", b"one"), name_bytes("b.mdb", b"two")]);
    let each = u32::try_from(ARCHIVE_MAX_UNPACKED / 2 + 1).unwrap();
    patch_central_size(&mut zip, "a.mdb", each);
    patch_central_size(&mut zip, "b.mdb", each);
    let err = ModSource::from_bytes("pair.zip", &zip, &dir, &[]).unwrap_err();
    match err {
        SourceError::UnpackedTooLarge { bytes, .. } => {
            assert_eq!(bytes, u64::from(each) * 2);
            assert!(bytes > ARCHIVE_MAX_UNPACKED);
        }
        other => panic!("expected the total-size error, got {other:?}"),
    }
}

#[test]
fn member_count_limit_is_exact() {
    let dir = test_dir("zip-bounds-count");

    // 4097 matching entries is refused.
    let mut too_many = vec![name_bytes("pack.mdb", b"tiny")];
    for i in 0..ARCHIVE_MAX_MEMBERS {
        too_many.push(name_bytes(&format!("r{i}.txt"), b""));
    }
    assert_eq!(too_many.len(), ARCHIVE_MAX_MEMBERS + 1);
    let zip = stored_zip(&too_many);
    let err = ModSource::from_bytes("many.zip", &zip, &dir, &[]).unwrap_err();
    match err {
        SourceError::TooManyMembers { from, count, limit } => {
            assert_eq!(from, "many.zip");
            assert_eq!(count, ARCHIVE_MAX_MEMBERS + 1);
            assert_eq!(limit, ARCHIVE_MAX_MEMBERS);
        }
        other => panic!("expected the member-limit error, got {other:?}"),
    }

    // Exactly 4096 is accepted, and unrelated entries do not count toward the limit.
    let mut boundary = vec![name_bytes("pack.mdb", b"tiny")];
    for i in 0..(ARCHIVE_MAX_MEMBERS - 1) {
        boundary.push(name_bytes(&format!("r{i}.txt"), b""));
    }
    boundary.push(name_bytes("notes.dat", b"ignored"));
    let zip = stored_zip(&boundary);
    let src = ModSource::from_bytes("boundary.zip", &zip, &dir, &[]).unwrap();
    assert_eq!(src.files.len(), 1);
    assert_eq!(src.readmes.len(), ARCHIVE_MAX_MEMBERS - 1);
}

#[test]
fn oversized_readmes_are_skipped_and_not_counted_in_the_budget() {
    let dir = test_dir("zip-bounds-readme");

    let over = stored_zip(&[
        name_bytes("pack.mdb", b"tiny"),
        name_bytes("big.txt", &vec![b'a'; README_MAX + 1]),
    ]);
    let src = ModSource::from_bytes("over.zip", &over, &dir, &[]).unwrap();
    assert_eq!(src.files.len(), 1);
    assert!(src.readmes.is_empty(), "oversized readme is skipped");

    let exact = stored_zip(&[
        name_bytes("pack.mdb", b"tiny"),
        name_bytes("exact.txt", &vec![b'b'; README_MAX]),
    ]);
    let src = ModSource::from_bytes("exact.zip", &exact, &dir, &[]).unwrap();
    assert_eq!(src.readmes.len(), 1);
    assert_eq!(src.readmes[0].0, "exact.txt");
    assert_eq!(src.readmes[0].1.len(), README_MAX);

    let mut huge = stored_zip(&[
        name_bytes("pack.mdb", b"tiny"),
        name_bytes("huge.txt", b"small"),
    ]);
    patch_central_size(
        &mut huge,
        "huge.txt",
        u32::try_from(ARCHIVE_MAX_UNPACKED + 1).unwrap(),
    );
    let src = ModSource::from_bytes("huge.zip", &huge, &dir, &[]).unwrap();
    assert_eq!(src.files.len(), 1);
    assert!(
        src.readmes.is_empty(),
        "an oversized readme is skipped rather than summed into the budget"
    );
}

#[test]
fn stored_entries_unpack_and_size_mismatches_are_refused() {
    let dir = test_dir("zip-bounds-stored");

    let zip = stored_zip(&[name_bytes("pack.mdb", b"stored mdb")]);
    let src = ModSource::from_bytes("stored.zip", &zip, &dir, &[]).unwrap();
    assert_eq!(std::fs::read(&src.files[0].path).unwrap(), b"stored mdb");

    let mut bad = stored_zip(&[name_bytes("broken.mdb", b"abc")]);
    patch_central_size(&mut bad, "broken.mdb", 99);
    let err = ModSource::from_bytes("bad.zip", &bad, &dir, &[]).unwrap_err();
    match err {
        SourceError::Zip(ZipError::Unsupported { member, reason, .. }) => {
            assert_eq!(member, "broken.mdb");
            assert!(reason.contains("stored member"), "{reason}");
        }
        other => panic!("expected the stored-size error, got {other:?}"),
    }
}
