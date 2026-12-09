//! MajorMUD Plus over a real socket (Layer 3): the `*` menu and its gate, and descriptions
//! in the line and full-screen editors. The engine's own tests
//! (`crates/silvermere-engine/tests/plus.rs`) pin the state machine; these pin the socket, the
//! login gate and the store round trip. The add-on's long screens are placeholders here: the
//! testkit's stock assets leave `WCCMMPLS.MSG` out.

use crate::common;

use common::m3::PROMPT;
use common::stock::{WAIT, login_to_menu, quit_to_menu};
use silvermere::Running;
use silvermere::config::Config;
use silvermere_auth::Role;
use silvermere_db::Db;
use silvermere_engine::{SeededRng, SystemClock};
use silvermere_testkit::TelnetClient;
use silvermere_types::ids::{AccountId, RoomId};
use silvermere_types::records::Description;

/// Every seeded account uses this password.
const PASSWORD: &str = "pluspass1";

/// The fixture world's first special room, where the characters meet.
fn room() -> RoomId {
    RoomId(common::special_rooms()[0])
}

/// The real server in this process, with the configuration adjusted first.
async fn start_with(url: &str, edit: impl FnOnce(&mut Config)) -> Running {
    let mut cfg = Config::default();
    cfg.server.telnet_bind = "127.0.0.1:0".into();
    cfg.server.admin_bind = "127.0.0.1:0".into();
    cfg.database.url = url.to_owned();
    edit(&mut cfg);
    silvermere::serve_in_process(cfg, SystemClock, SeededRng::new(7))
        .await
        .expect("starts")
}

/// The account `user` with `role`, created directly.
async fn seed_account(url: &str, user: &str, role: Role) -> AccountId {
    common::stock::add_account_with_roles(url, user, PASSWORD, &[role])
        .await
        .id
}

/// A stored character `load_player` accepts, in `room` with `copper` and `lives`.
async fn seed_character(
    url: &str,
    account: AccountId,
    user: &str,
    first: &str,
    room: RoomId,
    copper: u32,
    lives: i16,
) {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let mut c = common::stored_character(&user.to_uppercase(), first);
    c.room = room;
    c.coins.copper = copper;
    c.lives = lives;
    db.characters().insert(account, &c).await.unwrap();
    db.close().await;
}

async fn stored_description(url: &str, account: AccountId) -> Option<Description> {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let found = db.descriptions().get(account).await.unwrap();
    db.close().await;
    found
}

/// Logs in and opens the Plus menu; returns what the menu printed.
async fn plus_menu(c: &mut TelnetClient, user: &str) -> String {
    login_to_menu(c, user, PASSWORD).await;
    c.send_line("*").await.unwrap();
    c.until(r"\[MUDENT\]:", WAIT).await.unwrap().plain
}

/// `E` at the `[MAJORMUD]:` menu, up to the realm's prompt.
async fn enter_realm(c: &mut TelnetClient) {
    c.send_line("E").await.unwrap();
    c.until(PROMPT, WAIT).await.unwrap();
}

/// `X` from the description menu, back to the Plus menu.
async fn leave_submenu(c: &mut TelnetClient) {
    c.send_line("X").await.unwrap();
    c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
}

/// `X` from the Plus menu, back to `[MAJORMUD]:`.
async fn leave_plus(c: &mut TelnetClient) {
    c.send_line("X").await.unwrap();
    c.until(r"\[MAJORMUD\]:", WAIT).await.unwrap();
}

/// The realm's clean logoff, the module menu, `M`, and `*`: back at the Plus menu.
async fn back_to_plus(c: &mut TelnetClient, r: &Running, name: &str) {
    quit_to_menu(c, &r.to_engine, name).await;
    c.send_line("M").await.unwrap();
    c.until(r"\[MAJORMUD\]:", WAIT).await.unwrap();
    c.send_line("*").await.unwrap();
    c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
}

/// The `*` line and the Plus menu over a socket, for a player and a sysop; `*anything` opens
/// it too, and `X` returns to `[MAJORMUD]:`.
#[tokio::test]
async fn star_opens_the_plus_menu_over_socket() {
    let (_t, url) = common::seeded(&[]).await;
    let player = seed_account(&url, "player", Role::Player).await;
    seed_character(&url, player, "player", "Player", room(), 1_000, 0).await;
    let admin = seed_account(&url, "admin", Role::Sysop).await;
    seed_character(&url, admin, "admin", "Admin", room(), 1_000, 0).await;
    let r = start_with(&url, |cfg| cfg.game.plus.buy_life = true).await;

    let mut c = TelnetClient::connect(r.telnet_addr).await.unwrap();
    let menu = plus_menu(&mut c, "player").await;
    assert!(menu.contains("MajorMUD Plus"), "{menu}");
    assert!(menu.contains("Purchase an additional Life"), "{menu}");
    assert!(
        !menu.contains("View/Delete Character Descriptions"),
        "{menu}"
    );
    leave_plus(&mut c).await;
    c.send_line("*anything").await.unwrap();
    let again = c.until(r"\[MUDENT\]:", WAIT).await.unwrap().plain;
    assert!(again.contains("MajorMUD Plus"), "{again}");
    leave_plus(&mut c).await;

    let mut s = TelnetClient::connect(r.telnet_addr).await.unwrap();
    let sysop = plus_menu(&mut s, "admin").await;
    assert!(sysop.contains("Purchase an additional Life"), "{sysop}");
    assert!(
        sysop.contains("View/Delete Character Descriptions"),
        "{sysop}"
    );
    r.stop().await.unwrap();
}

/// With `game.addons` empty the Plus line is absent and `*` is the ordinary menu's refusal.
#[tokio::test]
async fn without_the_add_on_the_star_line_is_absent() {
    let (_t, url) = common::seeded(&[]).await;
    let plain = seed_account(&url, "plain", Role::Player).await;
    seed_character(&url, plain, "plain", "Plain", room(), 1_000, 0).await;
    let r = start_with(&url, |cfg| cfg.game.addons = Vec::new()).await;
    let mut c = TelnetClient::connect(r.telnet_addr).await.unwrap();
    login_to_menu(&mut c, "plain", PASSWORD).await;
    assert!(
        !c.plain().contains("MajorMUD Plus Extensions"),
        "{}",
        c.plain()
    );
    c.send_line("*").await.unwrap();
    let got = c.until(r"\[MAJORMUD\]:", WAIT).await.unwrap();
    assert!(got.plain.contains("Invalid Option."), "{}", got.plain);
    r.stop().await.unwrap();
}

/// A description is created in the line editor, read by another player's `LOOK`, edited, and
/// deleted by an empty save. The line editor starts from the stored text, so the empty save
/// clears the populated row first.
#[tokio::test]
async fn description_is_created_read_edited_and_deleted_over_socket() {
    let (_t, url) = common::seeded(&[]).await;
    let owner = seed_account(&url, "owner", Role::Player).await;
    seed_character(&url, owner, "owner", "Ann", room(), 1_000, 0).await;
    let watcher = seed_account(&url, "watcher", Role::Player).await;
    seed_character(&url, watcher, "watcher", "Bob", room(), 1_000, 0).await;
    let r = start_with(&url, |cfg| cfg.game.plus.need_approval = false).await;

    let mut a = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut a, "owner").await;
    a.send_line("D").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    a.send_line("D").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line("A tall traveller.").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line(".").await.unwrap();
    let saved = a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(saved.plain.contains("A tall traveller."), "{}", saved.plain);
    leave_submenu(&mut a).await;
    leave_plus(&mut a).await;
    enter_realm(&mut a).await;

    let mut b = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    login_to_menu(&mut b, "watcher", PASSWORD).await;
    enter_realm(&mut b).await;
    b.send_line("LOOK Ann").await.unwrap();
    let seen = b.until(PROMPT, WAIT).await.unwrap();
    assert!(seen.plain.contains("A tall traveller."), "{}", seen.plain);

    // edit: the line editor is seeded from the stored text
    back_to_plus(&mut a, &r, "Ann").await;
    a.send_line("D").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    a.send_line("D").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line("A short traveller.").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line(".").await.unwrap();
    let edited = a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        edited.plain.contains("A short traveller."),
        "{}",
        edited.plain
    );
    leave_submenu(&mut a).await;
    leave_plus(&mut a).await;
    enter_realm(&mut a).await;
    b.send_line("LOOK Ann").await.unwrap();
    let seen = b.until(PROMPT, WAIT).await.unwrap();
    assert!(seen.plain.contains("A short traveller."), "{}", seen.plain);

    // an empty save deletes the row: clear the one populated row, then stop
    back_to_plus(&mut a, &r, "Ann").await;
    a.send_line("D").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    a.send_line("D").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line("").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line(".").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    leave_submenu(&mut a).await;
    leave_plus(&mut a).await;
    enter_realm(&mut a).await;
    b.send_line("LOOK Ann").await.unwrap();
    let seen = b.until(PROMPT, WAIT).await.unwrap();
    assert!(!seen.plain.contains("traveller"), "{}", seen.plain);
    r.stop().await.unwrap();
    assert_eq!(stored_description(&url, owner).await, None);
}

/// The full-screen editor saves with Ctrl-G and aborts with Ctrl-O without changing the text.
#[tokio::test]
async fn description_full_screen_editor_saves_with_ctrl_g() {
    let (_t, url) = common::seeded(&[]).await;
    let owner = seed_account(&url, "owner", Role::Player).await;
    seed_character(&url, owner, "owner", "Ann", room(), 1_000, 0).await;
    let r = start_with(&url, |cfg| cfg.game.plus.need_approval = false).await;
    let mut c = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(80, 24);
    plus_menu(&mut c, "owner").await;
    c.send_line("D").await.unwrap();
    c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    c.send_line("D").await.unwrap();
    let screen = c.until("Ctrl-G Save", WAIT).await.unwrap();
    assert!(
        screen.plain.contains("Character Description"),
        "{}",
        screen.plain
    );
    c.send_raw(b"Hello").await.unwrap();
    c.send_raw(b"\x07").await.unwrap();
    let saved = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(saved.plain.contains("Hello"), "{}", saved.plain);

    c.send_line("D").await.unwrap();
    c.until("Ctrl-G Save", WAIT).await.unwrap();
    c.send_raw(b"\x0f").await.unwrap();
    let aborted = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(aborted.plain.contains("Hello"), "{}", aborted.plain);
    r.stop().await.unwrap();
    let stored = stored_description(&url, owner).await.expect("stored");
    assert_eq!(stored.text, "Hello");
    assert!(stored.approved);
}
