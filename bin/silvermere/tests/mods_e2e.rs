//! Nightmare Redux mod packs on a running server: `/v1/mods` previews, applies (backup,
//! hold, write, reload) and undoes them, and an apply whose reload is refused is rolled
//! back. The packs are the posted mods kept in silvermere-import's fixtures.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::Value;
use silvermere::config::{AdminCfg, TokenCfg, TokenScope};
use silvermere_types::ids::SpellNo;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const ADMIN: &str = "mods-admin-secret";
const WRITER: &str = "mods-writer-secret";

fn fixture(name: &str) -> Vec<u8> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/silvermere-import/tests/fixtures/mods")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Patch the central-directory declared uncompressed size for `name`.
fn forge_central_size(zip: &mut [u8], name: &str, size: u32) {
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

/// The folder the database at `url` is in: the server's data folder in these tests.
fn folder_of(url: &str) -> PathBuf {
    Path::new(url.trim_start_matches("sqlite://"))
        .parent()
        .unwrap()
        .to_owned()
}

/// One request with `Connection: close`; the status code and the body as JSON.
async fn http(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    token: &str,
    body: &[u8],
) -> (u16, Value) {
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let mut s = TcpStream::connect(addr).await.expect("connect admin");
    s.write_all(head.as_bytes()).await.unwrap();
    s.write_all(body).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(120), s.read_to_end(&mut raw))
        .await
        .expect("an answer within 2 minutes")
        .unwrap();
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let code = raw.split(' ').nth(1).unwrap().parse().unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let body = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        unchunk(body)
    } else {
        body.to_owned()
    };
    (code, serde_json::from_str(&body).unwrap_or(Value::Null))
}

fn unchunk(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((len, rest)) = s.split_once("\r\n") {
        let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        out.push_str(&rest[..n]);
        s = &rest[n + 2..];
    }
    out
}

fn steps(rec: &Value) -> Vec<String> {
    rec["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| format!("{}:{}", s["step"].as_str().unwrap(), s["ok"]))
        .collect()
}

/// Whether the running game has spell 2067 (one the Repent System adds).
async fn has_2067(r: &silvermere::Running) -> bool {
    common::stock::on_world(r, |w| w.spells.contains_key(&SpellNo(2067))).await
}

#[tokio::test]
async fn mods_apply_and_undo_on_a_running_server() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let r = common::stock::start_with(&url, |cfg| {
        cfg.data_dir = data.clone();
        cfg.admin = AdminCfg {
            tokens: vec![
                TokenCfg {
                    name: "owner".into(),
                    sha256: None,
                    token: Some(ADMIN.into()),
                    scopes: vec![TokenScope::Admin],
                },
                TokenCfg {
                    name: "builder".into(),
                    sha256: None,
                    token: Some(WRITER.into()),
                    scopes: vec![TokenScope::Read, TokenScope::Write],
                },
            ],
            ..Default::default()
        };
    })
    .await;
    let admin = r.admin_addr.expect("admin listener bound");
    let repent = fixture("Repent_System_v1.0.zip");
    let q = "?name=Repent_System_v1.0.zip";

    // an editor's world hold refuses a mod apply or undo until it is ended
    let (code, held) = http(admin, "POST", "/v1/world-hold", ADMIN, b"").await;
    assert_eq!(code, 200, "{held}");
    let hold_id = held["hold"].as_str().unwrap().to_owned();
    let (code, err) = http(admin, "POST", &format!("/v1/mods/apply{q}"), ADMIN, &repent).await;
    assert_eq!((code, err["error"].as_str()), (409, Some("held")), "{err}");
    let (code, err) = http(admin, "POST", "/v1/mods/none/undo", ADMIN, b"").await;
    assert_eq!((code, err["error"].as_str()), (409, Some("held")), "{err}");
    let (code, ended) = http(
        admin,
        "DELETE",
        &format!("/v1/world-hold/{hold_id}"),
        ADMIN,
        b"",
    )
    .await;
    assert_eq!(
        (code, ended["ended"].clone()),
        (200, serde_json::json!(true))
    );
    assert!(!has_2067(&r).await, "the refused apply changed nothing");

    // a preview changes nothing, and a write token may ask for one
    let (code, rec) = http(
        admin,
        "POST",
        &format!("/v1/mods/preview{q}"),
        WRITER,
        &repent,
    )
    .await;
    assert_eq!(code, 200, "{rec}");
    assert_eq!(rec["status"], "preview");
    assert_eq!(rec["counts"]["spells"]["added"], 2, "{}", rec["counts"]);
    assert!(!has_2067(&r).await, "a preview writes nothing");

    // applying wants the admin scope
    let (code, _) = http(
        admin,
        "POST",
        &format!("/v1/mods/apply{q}"),
        WRITER,
        &repent,
    )
    .await;
    assert_eq!(code, 403);
    // what is not a pack is refused with the record of why
    let (code, rec) = http(
        admin,
        "POST",
        "/v1/mods/preview?name=x.txt",
        ADMIN,
        b"hello",
    )
    .await;
    assert_eq!(
        (code, rec["error_code"].as_str()),
        (400, Some("bad_pack")),
        "{rec}"
    );
    // a forged oversized archive is refused before unpacking, with no record or scratch left
    let mut bomb = silvermere_import::zip::write(&[("bomb.mdb".to_string(), b"tiny".to_vec())]);
    let over = u32::try_from(silvermere_import::nmr::source::ARCHIVE_MAX_UNPACKED + 1).unwrap();
    forge_central_size(&mut bomb, "bomb.mdb", over);
    let (code, rec) = http(
        admin,
        "POST",
        "/v1/mods/preview?name=bomb.zip",
        WRITER,
        &bomb,
    )
    .await;
    assert_eq!(
        (code, rec["error_code"].as_str()),
        (400, Some("bad_pack")),
        "{rec}"
    );
    assert!(rec["error"].as_str().unwrap().contains("limit"), "{rec}");
    let scratch: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".mods-"))
        .collect();
    assert!(
        scratch.is_empty(),
        "no .mods-* scratch folders left: {scratch:?}"
    );
    let (code, list) = http(admin, "GET", "/v1/mods", WRITER, b"").await;
    assert_eq!(code, 200);
    assert_eq!(list["mods"].as_array().unwrap().len(), 0, "no record kept");
    let (code, _) = http(admin, "POST", "/v1/mods/preview?name=x.mdb", ADMIN, b"").await;
    assert_eq!(code, 400, "no file");

    // the apply: backed up, held, written and taken by the game
    let (code, rec) = http(admin, "POST", &format!("/v1/mods/apply{q}"), ADMIN, &repent).await;
    assert_eq!(code, 200, "{rec}");
    assert_eq!(rec["status"], "applied", "{rec}");
    assert_eq!(rec["by"], "owner");
    assert_eq!(
        steps(&rec),
        [
            "read:true",
            "plan:true",
            "backup:true",
            "hold:true",
            "write:true",
            "reload:true"
        ]
    );
    let backup = rec["backup"].as_str().unwrap();
    assert!(Path::new(backup).is_file(), "{backup}");
    let id = rec["id"].as_str().unwrap().to_owned();
    assert!(has_2067(&r).await, "the game has the new spell");
    assert!(data.join("mods").join(&id).join("undo.json").is_file());

    // again: the world has it already, and nothing is recorded
    let (code, rec) = http(admin, "POST", &format!("/v1/mods/apply{q}"), ADMIN, &repent).await;
    assert_eq!(
        (code, rec["status"].as_str()),
        (200, Some("unchanged")),
        "{rec}"
    );

    // a second mod on top, then the list, newest first
    let trader = fixture("5thWeaponTrader.zip");
    let (code, rec) = http(
        admin,
        "POST",
        "/v1/mods/apply?name=5thWeaponTrader.zip&only=items",
        ADMIN,
        &trader,
    )
    .await;
    assert_eq!(
        (code, rec["status"].as_str()),
        (200, Some("applied")),
        "{rec}"
    );
    assert_eq!(rec["only"], serde_json::json!(["items"]));
    let trader_id = rec["id"].as_str().unwrap().to_owned();
    let (code, list) = http(admin, "GET", "/v1/mods", WRITER, b"").await;
    assert_eq!(code, 200);
    let ids: Vec<&str> = list["mods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [trader_id.as_str(), id.as_str()]);
    assert!(
        list["mods"][0].get("changes").is_none(),
        "the list leaves the changes out"
    );
    let (code, full) = http(admin, "GET", &format!("/v1/mods/{id}"), WRITER, b"").await;
    assert_eq!(code, 200);
    assert_eq!(full["changes"].as_array().unwrap().len(), 15);
    assert_eq!(
        http(admin, "GET", "/v1/mods/nope", WRITER, b"").await.0,
        404
    );

    // the undo puts the world back, after a backup of its own
    let (code, _) = http(admin, "POST", &format!("/v1/mods/{id}/undo"), WRITER, b"").await;
    assert_eq!(code, 403);
    let (code, rec) = http(admin, "POST", &format!("/v1/mods/{id}/undo"), ADMIN, b"").await;
    assert_eq!(code, 200, "{rec}");
    assert_eq!(rec["status"], "undone");
    assert_eq!(rec["undone"]["by"], "owner");
    assert!(
        steps(&rec).ends_with(
            &[
                "undo:true",
                "backup:true",
                "hold:true",
                "write:true",
                "reload:true"
            ]
            .map(String::from)
        ),
        "{:?}",
        steps(&rec)
    );
    assert!(!has_2067(&r).await, "the spell is gone again");
    // only once
    let (code, rec) = http(admin, "POST", &format!("/v1/mods/{id}/undo"), ADMIN, b"").await;
    assert_eq!(code, 409, "{rec}");
    // the mod's reservation is gone, so an editor can hold the world again
    let (code, held) = http(admin, "POST", "/v1/world-hold", ADMIN, b"").await;
    assert_eq!(code, 200, "{held}");
    let hold_id = held["hold"].as_str().unwrap();
    let (code, _) = http(
        admin,
        "DELETE",
        &format!("/v1/world-hold/{hold_id}"),
        ADMIN,
        b"",
    )
    .await;
    assert_eq!(code, 200);

    tokio::time::timeout(Duration::from_secs(10), r.stop())
        .await
        .expect("stops")
        .expect("engine joins");
}

/// The game refusing the new world: the write is undone, the game reloads what it had, and
/// the record says so.
#[tokio::test]
async fn a_refused_reload_is_rolled_back() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());

    let reloads = Arc::new(AtomicU32::new(0));
    let seen = reloads.clone();
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let n = seen.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n == 0 {
                    Err("room 1/1326 has an exit to nowhere".to_owned())
                } else {
                    Ok(serde_json::json!({ "rooms": 1 }))
                }
            })
        }),
    };
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let before = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();

    let failed = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", Some(&game))
        .await
        .expect_err("the reload was refused");
    let rec = serde_json::to_value(&failed.record).unwrap();
    assert_eq!(rec["status"], "rolled_back", "{rec}");
    assert!(
        rec["error"].as_str().unwrap().contains("exit to nowhere"),
        "{rec}"
    );
    assert_eq!(reloads.load(Ordering::SeqCst), 2, "the old world reloaded");
    let after = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert!(after == before, "the world is as it was");
    // the record is kept, and an undo of it is refused
    let id = rec["id"].as_str().unwrap();
    let kept = installer.get(id).expect("kept");
    assert_eq!(
        serde_json::to_value(&kept).unwrap()["status"],
        "rolled_back"
    );
    assert!(
        installer
            .undo(id, "test", false, Some(&game))
            .await
            .is_err()
    );
}

/// A refused reload whose rollback write also fails says so, keeps the record that way, and
/// leaves the already-written mod in the world for the operator to restore from the backup.
#[tokio::test]
async fn a_failed_apply_rollback_reports_rollback_failed() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let broken = db.clone();
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let db = broken.clone();
            Box::pin(async move {
                db.close().await;
                Err("the game refused the new world".to_owned())
            })
        }),
    };

    let failed = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", Some(&game))
        .await
        .expect_err("the reload and its rollback failed");
    assert_eq!(failed.code, "reload_failed");
    assert_eq!(
        failed.record.status,
        silvermere::mods::Status::RollbackFailed
    );
    let error = failed.record.error.as_deref().unwrap_or_default();
    assert!(error.contains("rolling it back failed too"), "{error}");
    assert!(error.contains("restore the backup"), "{error}");
    let rendered = failed.record.render(false);
    assert!(!rendered.contains("nothing was changed"), "{rendered}");
    assert!(
        rendered.contains("FAILED: the rollback failed"),
        "{rendered}"
    );

    let id = failed.record.id.clone();
    let kept = installer.get(&id).expect("the failed rollback is kept");
    assert_eq!(kept.status, silvermere::mods::Status::RollbackFailed);

    db.reconnect().await.unwrap();
    let world = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert!(
        world.spells.iter().any(|s| s.number == SpellNo(2067)),
        "the first write stayed in the world"
    );
    let undo = installer
        .undo(&id, "test", false, Some(&game))
        .await
        .expect_err("rollback_failed is not applied");
    assert_eq!(undo.code, "not_applied");
}

/// An undo whose reload is refused and whose rollback write fails reports rollback_failed,
/// not applied: the database is in the undone state.
#[tokio::test]
async fn a_failed_undo_rollback_reports_rollback_failed() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let applied = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", None)
        .await
        .expect("applied");
    let id = applied.id.clone();

    let broken = db.clone();
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let db = broken.clone();
            Box::pin(async move {
                db.close().await;
                Err("the game refused the undone world".to_owned())
            })
        }),
    };
    let failed = installer
        .undo(&id, "test", false, Some(&game))
        .await
        .expect_err("the undo reload and rollback failed");
    assert_eq!(failed.code, "reload_failed");
    assert_eq!(
        failed.record.status,
        silvermere::mods::Status::RollbackFailed
    );
    let error = failed.record.error.as_deref().unwrap_or_default();
    assert!(error.contains("restore the backup"), "{error}");
    let kept = installer.get(&id).expect("the failed undo is kept");
    assert_eq!(
        kept.status,
        silvermere::mods::Status::RollbackFailed,
        "{kept:?}"
    );

    db.reconnect().await.unwrap();
    let world = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert!(
        !world.spells.iter().any(|s| s.number == SpellNo(2067)),
        "the undo stayed in the world"
    );
}

/// A committed apply whose record cannot be saved answers record_save_failed with the
/// applied status, rather than claiming success with no history.
#[tokio::test]
async fn an_apply_that_cannot_save_its_record_is_reported() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let data2 = data.clone();
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let data = data2.clone();
            Box::pin(async move {
                let id_dir = std::fs::read_dir(data.join("mods"))
                    .unwrap()
                    .flatten()
                    .map(|e| e.path())
                    .next()
                    .expect("the mod folder exists before the reload");
                std::fs::create_dir(id_dir.join("record.json")).unwrap();
                Ok(serde_json::json!({ "rooms": 1 }))
            })
        }),
    };
    let failed = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", Some(&game))
        .await
        .expect_err("the record could not be saved");
    assert_eq!(failed.code, "record_save_failed");
    assert_eq!(failed.record.status, silvermere::mods::Status::Applied);
    let error = failed.record.error.as_deref().unwrap_or_default();
    assert!(error.contains("record.json"), "{error}");
    assert!(error.contains("not saved"), "{error}");
    assert!(installer.get(&failed.record.id).is_none());
    let world = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert!(world.spells.iter().any(|s| s.number == SpellNo(2067)));
}

/// A committed undo whose record cannot be saved answers record_save_failed with the
/// undone status.
#[tokio::test]
async fn an_undo_that_cannot_save_its_record_is_reported() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let applied = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", None)
        .await
        .expect("applied");
    let id = applied.id.clone();
    let record = data.join("mods").join(&id).join("record.json");
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let record = record.clone();
            Box::pin(async move {
                std::fs::remove_file(&record).unwrap();
                std::fs::create_dir(&record).unwrap();
                Ok(serde_json::json!({ "rooms": 1 }))
            })
        }),
    };
    let failed = installer
        .undo(&id, "test", false, Some(&game))
        .await
        .expect_err("the record could not be saved");
    assert_eq!(failed.code, "record_save_failed");
    assert_eq!(failed.record.status, silvermere::mods::Status::Undone);
    let error = failed.record.error.as_deref().unwrap_or_default();
    assert!(error.contains("record.json"), "{error}");
    assert!(error.contains("not saved"), "{error}");
    let world = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert!(!world.spells.iter().any(|s| s.number == SpellNo(2067)));
}

/// Records are matched by action name ignoring case, and the conflict error names the
/// overlapping records as well as the later mod IDs.
#[tokio::test]
async fn later_mods_match_actions_by_case_and_name_the_records() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db);
    for (id, at, key) in [
        ("early", "2026-01-01T00:00:00Z", "Bow"),
        ("late", "2026-01-01T00:01:00Z", " bow "),
    ] {
        let dir = data.join("mods").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let rec = serde_json::json!({
            "id": id,
            "source": format!("{id}.zip"),
            "status": "applied",
            "at": at,
            "by": "test",
            "existing": "update",
            "packs": [],
            "counts": {},
            "changes": [{"table": "actions", "key": key, "name": "bow", "kind": "updated"}]
        });
        std::fs::write(dir.join("record.json"), serde_json::to_vec(&rec).unwrap()).unwrap();
    }
    assert!(
        installer
            .get("late")
            .unwrap()
            .touched()
            .contains("actions:bow")
    );
    let failed = installer
        .undo("early", "test", false, None)
        .await
        .expect_err("the later mod conflicts");
    assert_eq!(failed.code, "later_mods");
    let why = failed.record.error.as_deref().unwrap_or_default();
    assert!(why.contains("late"), "{why}");
    assert!(why.contains("actions:bow"), "{why}");
}

/// An undo whose reload is refused rolls back to the world as it was immediately before the
/// undo, including a later non-mod edit of the same record (not the older apply snapshot).
#[tokio::test]
async fn a_failed_undo_rolls_back_to_the_current_world() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let applied = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", None)
        .await
        .expect("applied");
    let id = applied.id.clone();

    // Play (or a later editor) changes a record this mod had changed.
    let key = silvermere_types::ids::RoomKey::new(1, 1326);
    let mut room = db.rooms().get(key).await.unwrap().unwrap();
    room.name = "Changed after the mod".into();
    db.rooms().put_content(&room).await.unwrap();
    let before_undo = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();

    let reloads = Arc::new(AtomicU32::new(0));
    let seen = reloads.clone();
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let n = seen.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n == 0 {
                    Err("the game refused the undone world".to_owned())
                } else {
                    Ok(serde_json::json!({ "rooms": 1 }))
                }
            })
        }),
    };
    let failed = installer
        .undo(&id, "test", false, Some(&game))
        .await
        .expect_err("the undo reload was refused");
    assert_eq!(failed.record.status, silvermere::mods::Status::Applied);
    assert_eq!(reloads.load(Ordering::SeqCst), 2, "the old world reloaded");
    let after = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert_eq!(
        after.rooms.iter().find(|r| r.key == key).unwrap().name,
        "Changed after the mod",
        "the undo rollback kept the current world, not the apply-time snapshot"
    );
    assert_eq!(after.spells, before_undo.spells);
}

/// A missing or corrupt `apply.json` must not turn a refused undo's rollback into a no-op:
/// the pre-undo world is restored from the snapshot taken under the hold.
#[tokio::test]
async fn a_failed_undo_rolls_back_without_apply_json() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let db = Arc::new(silvermere_db::Db::connect(&url).await.unwrap());
    let mut cfg = silvermere::config::Config::default();
    cfg.database.url = url.clone();
    cfg.data_dir = data.clone();
    let installer = silvermere::mods::Installer::new(cfg, db.clone());
    let bytes = fixture("Repent_System_v1.0.zip");
    let src = silvermere_import::nmr::source::ModSource::from_bytes(
        "Repent_System_v1.0.zip",
        &bytes,
        &data,
        &[],
    )
    .unwrap();
    let applied = installer
        .apply(&src, Some(&bytes), &Default::default(), "test", None)
        .await
        .expect("applied");
    let id = applied.id.clone();
    std::fs::remove_file(data.join("mods").join(&id).join("apply.json")).unwrap();
    let before_undo = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();

    let reloads = Arc::new(AtomicU32::new(0));
    let seen = reloads.clone();
    let game = silvermere_api::mods::Game {
        hold: Arc::new(|| Box::pin(async { Ok(Box::new(()) as silvermere_api::mods::Hold) })),
        reload: Arc::new(move || {
            let n = seen.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n == 0 {
                    Err("the game refused the undone world".to_owned())
                } else {
                    Ok(serde_json::json!({ "rooms": 1 }))
                }
            })
        }),
    };
    let failed = installer
        .undo(&id, "test", false, Some(&game))
        .await
        .expect_err("the undo reload was refused");
    assert_eq!(failed.record.status, silvermere::mods::Status::Applied);
    assert_eq!(reloads.load(Ordering::SeqCst), 2, "the old world reloaded");
    let after = silvermere_import::nmr::modpack::WorldContent::read(&db)
        .await
        .unwrap();
    assert!(
        after == before_undo,
        "the rollback restored the pre-undo world despite missing apply.json"
    );
}

/// `silvermere mod ...` with the server stopped: what is in a pack, a dry run, an apply with
/// its backup, the list and the undo.
#[test]
fn the_cli_applies_and_undoes_with_the_server_stopped() {
    let (_dir, url) = common::stock::fresh_db();
    let data = folder_of(&url);
    let pack = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/silvermere-import/tests/fixtures/mods/Repent_System_v1.0.zip");
    let pack = pack.to_str().unwrap();
    let run = |args: &[&str]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_silvermere"));
        c.current_dir(&data).arg("--data-dir").arg(&data).args(args);
        for (k, _) in std::env::vars().filter(|(k, _)| k.starts_with("SILVERMERE_")) {
            c.env_remove(k);
        }
        let o = c.env("SILVERMERE_DATABASE__URL", &url).output().unwrap();
        (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    };

    let (code, out, err) = run(&["mod", "show", pack]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Repent_System_v1.0.mdb"), "{out}");

    let (code, out, err) = run(&["mod", "apply", pack, "--dry-run"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("would change"), "{out}");
    assert!(!data.join("mods").exists(), "a dry run keeps no record");

    let (code, out, err) = run(&["mod", "apply", pack, "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let rec: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(rec["status"], "applied", "{rec}");
    assert_eq!(rec["by"], "cli");
    assert!(Path::new(rec["backup"].as_str().unwrap()).is_file());
    let id = rec["id"].as_str().unwrap().to_owned();

    let (code, out, _) = run(&["mod", "apply", pack]);
    assert_eq!(code, 0);
    assert!(out.contains("changes nothing"), "{out}");

    let (code, out, err) = run(&["mod", "list"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(&id) && out.contains("applied"), "{out}");

    let (code, out, err) = run(&["mod", "report", &id, "--fields"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("1/1326"), "{out}");

    let (code, out, err) = run(&["mod", "undo", &id, "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let rec: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(rec["status"], "undone", "{rec}");
    let (code, _, err) = run(&["mod", "undo", &id]);
    assert_ne!(code, 0, "only once: {err}");
}
