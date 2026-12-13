//! The migrations apply cleanly (and twice) on the configured backend, and `TestDb`
//! hands out isolated databases.

use crate::common;

use silvermere_db::{Db, Dialect, TestDb, WorldImport, world_import};
use silvermere_types::flags::RoomFlags;
use silvermere_types::ids::{RoomId, RoomKey};
use sqlx::migrate::Migrator;

// the first release shipped migrations 0001 and 0002: the oldest openable base.
const OLDEST_SUPPORTED: i64 = 2;

#[tokio::test]
async fn migrations_apply_and_are_idempotent() {
    // migrated by this call, not cloned from the template the other tests copy
    let test = TestDb::from_env_migrating().await.expect("test database");
    // a second run is a no-op
    test.migrate().await.unwrap();
    let dialect = test.dialect();
    assert_eq!(dialect, Dialect::from_url(test.url()).unwrap());
    assert_eq!(test.rooms().all().await.unwrap(), vec![]);
    assert_eq!(test.characters().count().await.unwrap(), 0);
    test.close().await;
}

// The Plus descriptions migration (0004) was in the tree before the registry table was added;
// a database that applied it must gain 0005 on the next start, not fail on a changed 0004.
// The intermediate branch state that had the registry in 0004 is not covered: it was never
// released, and a database from it is recreated under the pre-release rule (docs/install.md).
#[tokio::test]
async fn a_descriptions_database_gains_the_registry_table() {
    let test = TestDb::from_env_unmigrated().await.unwrap();
    let full = test.dialect().migrator();
    let through_descriptions: Vec<_> = full.iter().filter(|m| m.version <= 4).cloned().collect();
    Migrator::with_migrations(through_descriptions)
        .run(&test.pool())
        .await
        .unwrap();

    test.migrate().await.unwrap();
    assert!(test.registries().get("Nobody").await.unwrap().is_none());
    test.close().await;
}

#[tokio::test]
async fn a_first_release_database_upgrades_and_keeps_its_players() {
    let test = TestDb::from_env_unmigrated().await.unwrap();

    // the schema the first release shipped
    let full = test.dialect().migrator();
    let base: Vec<_> = full
        .iter()
        .filter(|m| m.version <= OLDEST_SUPPORTED)
        .cloned()
        .collect();
    assert_eq!(base.len(), 2, "the first release shipped 0001 and 0002");
    Migrator::with_migrations(base)
        .run(&test.pool())
        .await
        .unwrap();

    // the rows that release held
    sqlx::raw_sql(include_str!("fixtures/v0_1_0.sql"))
        .execute(&test.pool())
        .await
        .unwrap();

    // every migration since, as a start applies them
    test.migrate().await.unwrap();

    // what the server reads afterwards: every row the fixture loaded
    let account = test.accounts().by_username("Mira").await.unwrap().unwrap();
    assert_eq!(account.account.roles, vec!["player".to_owned()]);
    assert_eq!(
        world_import::state(&test).await.unwrap(),
        WorldImport::Finished
    );

    let row = test
        .characters()
        .by_account(account.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.account, account.id);
    assert_eq!(row.character.userid, "Mira");
    assert_eq!(row.character.firstname, "Mirabel");
    assert_eq!(row.character.level, 7);
    assert_eq!(row.character.version, 22);
    // its child rows
    assert_eq!(row.character.spells[0].0, 1);
    assert_eq!(row.character.spellvals[0], 5);
    assert_eq!(row.character.spellrnds[0], 3);
    assert_eq!(row.character.items[0].0, 1);
    assert_eq!(row.character.itemuses[0], 4);
    assert_eq!(row.character.keys[0].0, 1);
    assert_eq!(row.character.keyuses[0], 4);
    assert_eq!(row.character.worn[0].0, 1);
    assert_eq!(row.character.wornuses[0], 4);
    assert_eq!(row.character.spellbook[0].0, 1);
    assert_eq!(row.character.trailmaps[0].0, 1);
    assert_eq!(row.character.trailrooms[0].0, 2140);
    assert_eq!(row.character.abils[0].0.code(), 1);
    assert_eq!(row.character.abils[0].1, 3);

    // the room, its state and its child rows
    let room = test
        .rooms()
        .get(RoomKey::new(1, 2140))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(room.name, "The Old Road");
    assert_eq!(room.owner, "Mira");
    assert_eq!(room.coins.copper, 17);
    assert!(room.flags.contains(RoomFlags::SPECALIVE));
    assert_eq!(room.exits[0].target, RoomId(2139));
    assert_eq!(room.items[0].item.0, 1);
    assert_eq!(room.items[0].uses, 4);
    assert_eq!(room.items[0].count, 2);
    assert_eq!(room.monsters[0].0, 1);
    assert_eq!(room.placed[0].0, 1);

    test.close().await;
}

#[tokio::test]
async fn test_databases_are_isolated() {
    let a = common::db().await;
    let b = common::db().await;
    let mut seq = common::Seq::new(40);
    a.messages()
        .insert(&common::message(&mut seq, 1))
        .await
        .unwrap();
    assert_eq!(a.messages().all().await.unwrap().len(), 1);
    assert_eq!(b.messages().all().await.unwrap().len(), 0);
    a.close().await;
    b.close().await;
}

#[tokio::test]
async fn sqlite_temp_is_always_available() {
    let t = TestDb::sqlite_temp().await.unwrap();
    assert_eq!(t.dialect(), Dialect::Sqlite);
    assert!(t.url().starts_with("sqlite:"));
    assert_eq!(t.events().count().await.unwrap(), 0);
    t.close().await;
}

#[tokio::test]
async fn in_memory_sqlite_works_with_one_connection() {
    let db = Db::connect_and_migrate("sqlite://").await.unwrap();
    assert_eq!(db.characters().count().await.unwrap(), 0);
    db.close().await;
}

#[tokio::test]
async fn unsupported_url_is_refused() {
    assert!(matches!(
        Db::connect("mysql://nope").await,
        Err(silvermere_db::DbError::UnsupportedUrl(_))
    ));
}

/// A database a vanilla silvermere made (its migrations 0001 to 0003, unchanged since
/// v1.0.0) upgrades in place: the next start adds 1000 `script_state` and keeps the data.
#[tokio::test]
async fn a_vanilla_database_upgrades_in_place() {
    let dir = std::env::temp_dir().join(format!("sm-vanilla-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations/sqlite");
    for name in [
        "0001_schema.sql",
        "0002_world_import.sql",
        "0003_moderation.sql",
    ] {
        std::fs::copy(format!("{src}/{name}"), dir.join(name)).unwrap();
    }
    let vanilla = sqlx::migrate::Migrator::new(dir.as_path()).await.unwrap();
    let file = dir.join("silvermere.db");
    let url = format!("sqlite://{}?mode=rwc", file.display());

    let db = Db::connect(&url).await.unwrap();
    vanilla.run(&db.pool()).await.unwrap();
    sqlx::query("INSERT INTO accounts (username, password_hash, created) VALUES ('ann', '', '2026-01-01T00:00:00Z')")
        .execute(&db.pool())
        .await
        .unwrap();
    db.close().await;

    let db = Db::connect_and_migrate(&url).await.unwrap();
    let ann = db
        .accounts()
        .by_username("ann")
        .await
        .unwrap()
        .expect("ann kept");
    db.script_state()
        .put(ann.id, "tactic", "sAegis")
        .await
        .unwrap();
    assert_eq!(db.script_state().all().await.unwrap().len(), 1);
    db.close().await;
    std::fs::remove_dir_all(&dir).ok();
}
