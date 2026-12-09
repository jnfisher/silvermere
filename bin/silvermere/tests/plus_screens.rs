//! MajorMUD Plus's long screens over a socket: the add-on's `WCCMMPLS.MSG` supplies the
//! menu, description, about, sysop, registry and information screens. The default run, which
//! is the one CI runs, uses the synthetic fixture under `fixtures/plus/`. Set
//! `SILVERMERE_PLUS_MSG` to a licensed `WCCMMPLS.MSG` to run the stock assertions as a local
//! check instead; the licensed file cannot be committed, so CI does not run that branch. The
//! v10 recording of stock Plus (`tests/captures/plus-v10/`) is the oracle for their layout
//! and wording.

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use common::stock::WAIT;
use silvermere::config::Config;
use silvermere_auth::Role;
use silvermere_db::Db;
use silvermere_engine::{SeededRng, SystemClock};
use silvermere_testkit::TelnetClient;
use silvermere_types::ids::{AccountId, RoomId};

const PASSWORD: &str = "pluspass1";

fn room() -> RoomId {
    RoomId(common::special_rooms()[0])
}

/// A temp `<data_dir>/assets` directory, removed when the test finishes.
struct TempData(PathBuf);

impl Drop for TempData {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A temp `<data_dir>/assets`: the stock assets plus the synthetic or licensed Plus file.
fn assets_dir() -> TempData {
    // the sequence keeps two tests in this binary from sharing (and deleting) one directory
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("plus-screens-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let assets = dir.join("assets");
    fs::create_dir_all(&assets).unwrap();
    for entry in fs::read_dir(silvermere_testkit::stock::assets_dir()).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_file() {
            fs::copy(entry.path(), assets.join(entry.file_name())).unwrap();
        }
    }
    let plus = match std::env::var_os("SILVERMERE_PLUS_MSG") {
        Some(path) => fs::read(path).expect("SILVERMERE_PLUS_MSG"),
        None => include_bytes!("fixtures/plus/WCCMMPLS.MSG").to_vec(),
    };
    fs::write(assets.join("WCCMMPLS.MSG"), plus).unwrap();
    TempData(dir)
}

async fn seed_character(url: &str, account: AccountId, user: &str, first: &str) {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let mut c = common::stored_character(&user.to_uppercase(), first);
    c.room = room();
    db.characters().insert(account, &c).await.unwrap();
    db.close().await;
}

#[tokio::test]
async fn the_installed_plus_screens_are_rendered() {
    let (_t, url) = common::seeded(&[]).await;
    let player = common::stock::add_account_with_roles(&url, "player", PASSWORD, &[Role::Player])
        .await
        .id;
    seed_character(&url, player, "player", "Player").await;
    let admin = common::stock::add_account_with_roles(&url, "admin", PASSWORD, &[Role::Sysop])
        .await
        .id;
    seed_character(&url, admin, "admin", "Admin").await;

    let data = assets_dir();
    let mut cfg = Config::default();
    cfg.server.telnet_bind = "127.0.0.1:0".into();
    cfg.server.admin_bind = "127.0.0.1:0".into();
    cfg.database.url = url;
    // the stock menu's `[L]` is the add-on's, and the port offers it only under `buy_life`
    cfg.game.plus.buy_life = true;
    cfg.data_dir = data.0.clone();
    let r = silvermere::serve_in_process(cfg, SystemClock, SeededRng::new(7))
        .await
        .expect("starts");

    let licensed = std::env::var_os("SILVERMERE_PLUS_MSG").is_some();
    let mut c = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(100, 60);
    common::stock::login_to_menu(&mut c, "player", PASSWORD).await;

    c.send_line("*").await.unwrap();
    let menu = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        !menu.plain.contains("text is not installed"),
        "{}",
        menu.plain
    );
    assert!(menu.plain.contains("{Realm Of Legends}"), "{}", menu.plain);
    assert!(
        menu.plain.contains("Purchase an additional Life"),
        "{}",
        menu.plain
    );
    if licensed {
        assert!(menu.plain.contains("P l u s"), "{}", menu.plain);
        assert!(menu.plain.contains("1.0e-WG3NT"), "{}", menu.plain);
        assert!(
            menu.plain.contains("Character Descriptions"),
            "{}",
            menu.plain
        );
        assert!(
            menu.plain.contains("Character Registries"),
            "{}",
            menu.plain
        );
    } else {
        assert!(
            menu.plain.contains("Synthetic Plus Main Menu"),
            "{}",
            menu.plain
        );
    }

    c.send_line("I").await.unwrap();
    let info = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        !info.plain.contains("text is not installed"),
        "{}",
        info.plain
    );
    assert!(!info.plain.contains("Copyright"), "{}", info.plain);
    if licensed {
        assert!(
            info.plain.contains("MajorMUD Plus Entertainment Edition"),
            "{}",
            info.plain
        );
    }
    if !licensed {
        assert!(
            info.plain.contains("Synthetic Plus Information"),
            "{}",
            info.plain
        );
        // the copyright line goes; the rest of the screen must stay
        assert!(
            info.plain.contains("After the copyright line."),
            "{}",
            info.plain
        );
    }

    c.send_line("D").await.unwrap();
    let description = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        !description.plain.contains("text is not installed"),
        "{}",
        description.plain
    );
    if licensed {
        assert!(
            description.plain.contains("Current Description"),
            "{}",
            description.plain
        );
    } else {
        assert!(
            description.plain.contains("Random Character Descriptions"),
            "{}",
            description.plain
        );
    }
    c.send_line("A").await.unwrap();
    let about = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        !about.plain.contains("text is not installed"),
        "{}",
        about.plain
    );
    if licensed {
        assert!(
            about
                .plain
                .contains("Character Descriptions are user definable"),
            "{}",
            about.plain
        );
    } else {
        assert!(
            about.plain.contains("About Silvermere Plus"),
            "{}",
            about.plain
        );
    }
    c.send_line("X").await.unwrap();
    c.until(r"\[MUDENT\]:", WAIT).await.unwrap();

    c.send_line("R").await.unwrap();
    let registry = c.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    assert!(
        !registry.plain.contains("text is not installed"),
        "{}",
        registry.plain
    );
    if licensed {
        assert!(
            registry.plain.contains("MajorMUD Registry"),
            "{}",
            registry.plain
        );
        assert!(
            registry.plain.contains("Create/Edit your Registry entry"),
            "{}",
            registry.plain
        );
    } else {
        assert!(
            registry.plain.contains("Synthetic Character Registry"),
            "{}",
            registry.plain
        );
    }
    c.send_line("X").await.unwrap();
    c.until(r"\[MUDENT\]:", WAIT).await.unwrap();

    let mut s = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(100, 60);
    common::stock::login_to_menu(&mut s, "admin", PASSWORD).await;
    s.send_line("*").await.unwrap();
    s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    s.send_line("S").await.unwrap();
    let sysop = s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        !sysop.plain.contains("text is not installed"),
        "{}",
        sysop.plain
    );
    if licensed {
        assert!(
            sysop.plain.contains("Entertainment Edition - Sysop Menu"),
            "{}",
            sysop.plain
        );
        assert!(
            sysop.plain.contains("Approve a user's Description"),
            "{}",
            sysop.plain
        );
    } else {
        assert!(
            sysop.plain.contains("Synthetic Plus Sysop Tools"),
            "{}",
            sysop.plain
        );
    }

    r.stop().await.unwrap();
}
