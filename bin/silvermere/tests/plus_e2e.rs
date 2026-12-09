//! MajorMUD Plus over a real socket (Layer 3): the `*` menu and its gate, descriptions in the
//! line and full-screen editors, approval, the sysop tools, the description charge, the
//! character registries and the life purchase. The engine's own tests
//! (`crates/silvermere-engine/tests/plus.rs`) pin the state machine; these pin the socket, the
//! login gate and the store round trip. The add-on's long screens are placeholders here: the
//! testkit's stock assets leave `WCCMMPLS.MSG` out. `tests/plus_screens.rs` renders them in a
//! process of its own with an installed file.

use crate::common;

use common::m3::{PROMPT, escape};
use common::stock::{WAIT, login_to_menu, quit_to_menu};
use silvermere::Running;
use silvermere::config::Config;
use silvermere_auth::Role;
use silvermere_db::Db;
use silvermere_engine::{SeededRng, SystemClock};
use silvermere_testkit::TelnetClient;
use silvermere_types::ids::{AccountId, RoomId};
use silvermere_types::records::{Character, Description, Registry};

/// Every seeded account uses this password.
const PASSWORD: &str = "pluspass1";

/// The fixture world's first special room, where the characters meet.
fn room() -> RoomId {
    RoomId(common::special_rooms()[0])
}

async fn start(url: &str) -> Running {
    start_with(url, |_| {}).await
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

/// A registry row keyed by the character's first name.
async fn seed_registry(url: &str, firstname: &str, line: &str, age: u16) {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let mut r = Registry {
        age,
        ..Registry::default()
    };
    r.lines[0] = line.to_owned();
    db.registries().put(firstname, &r).await.unwrap();
    db.close().await;
}

/// A description row for `account`, approved or pending.
async fn seed_description(url: &str, account: AccountId, text: &str, approved: bool) {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let d = Description {
        text: text.to_owned(),
        approved,
        updated: 0,
    };
    db.descriptions().put(account, &d).await.unwrap();
    db.close().await;
}

async fn stored_description(url: &str, account: AccountId) -> Option<Description> {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let found = db.descriptions().get(account).await.unwrap();
    db.close().await;
    found
}

async fn stored_registry(url: &str, firstname: &str) -> Option<Registry> {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let found = db.registries().get(firstname).await.unwrap();
    db.close().await;
    found
}

async fn stored_record(url: &str, account: AccountId) -> Character {
    let db = Db::connect_and_migrate(url).await.unwrap();
    let found = db
        .characters()
        .by_account(account)
        .await
        .unwrap()
        .expect("the stored character")
        .character;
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

/// An unapproved description is hidden from another player until a sysop approves it; `V`,
/// `A` and `D` are the sysop tools, and `A` answers `Done.` even with no record.
#[tokio::test]
async fn unapproved_description_is_hidden_then_approved() {
    const TEXT: &str = "Pending PLUS prose.";
    let (_t, url) = common::seeded(&[]).await;
    let owner = seed_account(&url, "owner", Role::Player).await;
    seed_character(&url, owner, "owner", "Ann", room(), 1_000, 0).await;
    let watcher = seed_account(&url, "watcher", Role::Player).await;
    seed_character(&url, watcher, "watcher", "Bob", room(), 1_000, 0).await;
    let admin = seed_account(&url, "admin", Role::Sysop).await;
    seed_character(&url, admin, "admin", "Admin", room(), 1_000, 0).await;
    let r = start(&url).await;

    let mut a = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut a, "owner").await;
    a.send_line("D").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    a.send_line("D").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line(TEXT).await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line(".").await.unwrap();
    let saved = a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(saved.plain.contains(TEXT), "{}", saved.plain);
    assert!(
        saved
            .plain
            .contains("This description has not been approved yet."),
        "{}",
        saved.plain
    );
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
    let hidden = b.until(PROMPT, WAIT).await.unwrap();
    assert!(!hidden.plain.contains(TEXT), "{}", hidden.plain);

    let mut s = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut s, "admin").await;
    s.send_line("S").await.unwrap();
    s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    s.send_line("V").await.unwrap();
    s.until(&escape("View which user's description? "), WAIT)
        .await
        .unwrap();
    s.send_line("owner").await.unwrap();
    let viewed = s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(viewed.plain.contains(TEXT), "{}", viewed.plain);
    assert!(
        viewed
            .plain
            .contains("This description has not been validated yet."),
        "{}",
        viewed.plain
    );

    s.send_line("A").await.unwrap();
    s.until(&escape("Approve which user's description? "), WAIT)
        .await
        .unwrap();
    s.send_line("owner").await.unwrap();
    let approved = s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(approved.plain.contains("Done."), "{}", approved.plain);
    b.send_line("LOOK Ann").await.unwrap();
    let shown = b.until(PROMPT, WAIT).await.unwrap();
    assert!(shown.plain.contains(TEXT), "{}", shown.plain);

    s.send_line("D").await.unwrap();
    s.until(&escape("Delete which user's description? "), WAIT)
        .await
        .unwrap();
    s.send_line("owner").await.unwrap();
    let deleted = s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        deleted
            .plain
            .contains("Deleting the description for owner:"),
        "{}",
        deleted.plain
    );
    b.send_line("LOOK Ann").await.unwrap();
    let gone = b.until(PROMPT, WAIT).await.unwrap();
    assert!(!gone.plain.contains(TEXT), "{}", gone.plain);

    s.send_line("A").await.unwrap();
    s.until(&escape("Approve which user's description? "), WAIT)
        .await
        .unwrap();
    s.send_line("ghost").await.unwrap();
    let quirk = s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(quirk.plain.contains("Done."), "{}", quirk.plain);
    r.stop().await.unwrap();
    assert_eq!(stored_description(&url, owner).await, None);
}

/// The sysop's listing prints the hint, every pending user-id and the count in one burst, as
/// the plus-describe-approval capture shows.
#[tokio::test]
async fn sysop_listing_prints_the_names_and_the_count_at_once() {
    let (_t, url) = common::seeded(&[]).await;
    let one = seed_account(&url, "one", Role::Player).await;
    let two = seed_account(&url, "two", Role::Player).await;
    seed_description(&url, one, "first pending", false).await;
    seed_description(&url, two, "second pending", false).await;
    let admin = seed_account(&url, "admin", Role::Sysop).await;
    seed_character(&url, admin, "admin", "Admin", room(), 1_000, 0).await;
    let r = start(&url).await;

    let mut s = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut s, "admin").await;
    s.send_line("S").await.unwrap();
    s.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    s.send_line("L").await.unwrap();
    let listed = s.until("2 descriptions found.", WAIT).await.unwrap();
    assert!(
        listed.plain.contains("Press <enter> to stop the listing."),
        "{}",
        listed.plain
    );
    assert!(listed.plain.contains("one"), "{}", listed.plain);
    assert!(listed.plain.contains("two"), "{}", listed.plain);
    r.stop().await.unwrap();
}

/// The description charge: the confirmation, a `no` back to the menu, the copper-only refusal
/// when the charge cannot be paid, and a paid save.
#[tokio::test]
async fn description_charge_confirmation_over_socket() {
    let (_t, url) = common::seeded(&[]).await;
    let spender = seed_account(&url, "spender", Role::Player).await;
    seed_character(&url, spender, "spender", "Spender", room(), 100, 0).await;
    let payer = seed_account(&url, "payer", Role::Player).await;
    seed_character(&url, payer, "payer", "Payer", room(), 1_000, 0).await;
    let r = start_with(&url, |cfg| {
        cfg.game.plus.need_approval = false;
        cfg.game.plus.desc_copper = 500;
    })
    .await;

    let mut a = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut a, "spender").await;
    a.send_line("D").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    a.send_line("D").await.unwrap();
    let confirm = a
        .until(&escape("Do you wish to continue? "), WAIT)
        .await
        .unwrap();
    assert!(
        confirm.plain.contains("This will cost you 500 copper."),
        "{}",
        confirm.plain
    );
    a.send_line("N").await.unwrap();
    a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    a.send_line("D").await.unwrap();
    a.until(&escape("Do you wish to continue? "), WAIT)
        .await
        .unwrap();
    a.send_line("Y").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line("priced prose").await.unwrap();
    a.until(r"\n:", WAIT).await.unwrap();
    a.send_line(".").await.unwrap();
    let refused = a.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        refused
            .plain
            .contains("You do not have enough copper to change your description."),
        "{}",
        refused.plain
    );
    assert!(refused.plain.contains("priced prose"), "{}", refused.plain);

    let mut b = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut b, "payer").await;
    b.send_line("D").await.unwrap();
    b.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    b.send_line("D").await.unwrap();
    b.until(&escape("Do you wish to continue? "), WAIT)
        .await
        .unwrap();
    b.send_line("Y").await.unwrap();
    b.until(r"\n:", WAIT).await.unwrap();
    b.send_line("priced prose").await.unwrap();
    b.until(r"\n:", WAIT).await.unwrap();
    b.send_line(".").await.unwrap();
    let ok = b.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(ok.plain.contains("priced prose"), "{}", ok.plain);
    r.stop().await.unwrap();
    assert_eq!(stored_description(&url, spender).await, None);
    assert_eq!(stored_record(&url, spender).await.coins.copper, 100);
    let paid = stored_description(&url, payer).await.expect("the paid one");
    assert_eq!(paid.text, "priced prose");
    assert!(paid.approved);
    assert_eq!(stored_record(&url, payer).await.coins.copper, 500);
}

/// The registry editor saves the card; `L` reads it by first name, refuses an account user-id,
/// and `MUDREG` prints the same card in the realm. Stock has only the BBS-global `/mudreg`
/// and parses in-realm `MUDREG` as speech; the in-realm command is the port's designed
/// difference (docs/differences.md, "MajorMUD Plus").
#[tokio::test]
async fn registry_edits_saves_and_shows_the_card() {
    let (_t, url) = common::seeded(&[]).await;
    let id = seed_account(&url, "kore", Role::Player).await;
    seed_character(&url, id, "kore", "Aldric", room(), 1_000, 0).await;
    let r = start(&url).await;
    let mut c = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut c, "kore").await;
    c.send_line("R").await.unwrap();
    c.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    c.send_line("E").await.unwrap();
    c.until("Current registry settings:", WAIT).await.unwrap();
    for value in ["Highport", "."] {
        c.send_line("1").await.unwrap();
        c.until("Your character's birthplace: ", WAIT)
            .await
            .unwrap();
        c.send_line(value).await.unwrap();
        c.until("Choice:", WAIT).await.unwrap();
    }
    c.send_line("1").await.unwrap();
    c.until("Your character's birthplace: ", WAIT)
        .await
        .unwrap();
    c.send_line("Highport").await.unwrap();
    c.until("Choice:", WAIT).await.unwrap();
    c.send_line("11").await.unwrap();
    c.until("Age: ", WAIT).await.unwrap();
    c.send_line("42").await.unwrap();
    c.until("Choice:", WAIT).await.unwrap();
    c.send_line("X").await.unwrap();
    c.until(r"\[MUDREG\]:", WAIT).await.unwrap();

    c.send_line("L").await.unwrap();
    c.until(&escape("Lookup which user? "), WAIT).await.unwrap();
    c.send_line("Aldric").await.unwrap();
    let card = c.until(&escape("Lookup which user? "), WAIT).await.unwrap();
    assert!(card.plain.contains("Name: Aldric"), "{}", card.plain);
    assert!(card.plain.contains("Highport"), "{}", card.plain);
    assert!(card.plain.contains("Age: 42"), "{}", card.plain);
    c.send_line("kore").await.unwrap();
    let missing = c.until(&escape("Lookup which user? "), WAIT).await.unwrap();
    assert!(
        missing.plain.contains("User not found!"),
        "{}",
        missing.plain
    );
    c.send_line("x").await.unwrap();
    c.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    leave_submenu(&mut c).await;
    leave_plus(&mut c).await;
    enter_realm(&mut c).await;
    c.send_line("MUDREG Aldric").await.unwrap();
    let command = c.until(PROMPT, WAIT).await.unwrap();
    assert!(command.plain.contains("Highport"), "{}", command.plain);
    assert!(command.plain.contains("Age: 42"), "{}", command.plain);
    r.stop().await.unwrap();
    let stored = stored_registry(&url, "Aldric").await.expect("the registry");
    assert_eq!(stored.age, 42);
    assert_eq!(stored.lines[0], "Highport");
    assert_eq!(stored.lines[1], "");
}

/// Registry search starts at A and prints the hint, the names and the count in one burst; a
/// sysop `R` removes one. A non-sysop is not offered `R` and gets the ordinary refusal for it.
#[tokio::test]
async fn registry_search_and_remove() {
    let (_t, url) = common::seeded(&[]).await;
    seed_registry(&url, "Anvil", "A line", 0).await;
    seed_registry(&url, "Bramble", "B line", 0).await;
    seed_registry(&url, "Cinder", "C line", 0).await;
    let admin = seed_account(&url, "admin", Role::Sysop).await;
    seed_character(&url, admin, "admin", "Admin", room(), 1_000, 0).await;
    let reader = seed_account(&url, "reader", Role::Player).await;
    seed_character(&url, reader, "reader", "Reader", room(), 1_000, 0).await;
    let r = start_with(&url, |cfg| cfg.game.sec_fast = 86_400).await;

    let mut s = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut s, "admin").await;
    s.send_line("R").await.unwrap();
    let menu = s.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    assert!(
        menu.plain.contains("Remove a Registry entry"),
        "{}",
        menu.plain
    );
    s.send_line("S").await.unwrap();
    s.until(&escape("Start listing at what letter (enter='a'):"), WAIT)
        .await
        .unwrap();
    s.send_line("").await.unwrap();
    // the listing is one burst, as the plus-registry-stop-early capture shows
    let found = s.until("3 registry entries found.", WAIT).await.unwrap();
    assert!(
        found.plain.contains("Press <enter> to stop the listing."),
        "{}",
        found.plain
    );
    assert!(found.plain.contains("Anvil"), "{}", found.plain);
    assert!(found.plain.contains("Bramble"), "{}", found.plain);
    assert!(found.plain.contains("Cinder"), "{}", found.plain);

    s.send_line("R").await.unwrap();
    s.until(&escape("Remove which user? "), WAIT).await.unwrap();
    s.send_line("Bramble").await.unwrap();
    let removed = s.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    assert!(
        removed
            .plain
            .contains("Removed custom registry for Bramble"),
        "{}",
        removed.plain
    );

    s.send_line("S").await.unwrap();
    s.until(&escape("Start listing at what letter (enter='a'):"), WAIT)
        .await
        .unwrap();
    s.send_line("").await.unwrap();
    let names = s.until("2 registry entries found.", WAIT).await.unwrap();
    assert!(!names.plain.contains("Bramble"), "{}", names.plain);
    assert!(names.plain.contains("Cinder"), "{}", names.plain);

    let mut p = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut p, "reader").await;
    p.send_line("R").await.unwrap();
    let plain_menu = p.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    assert!(
        !plain_menu.plain.contains("Remove a Registry entry"),
        "{}",
        plain_menu.plain
    );
    p.send_line("R").await.unwrap();
    let refused = p.until(r"\[MUDREG\]:", WAIT).await.unwrap();
    assert!(
        refused.plain.contains("Invalid Entry!"),
        "{}",
        refused.plain
    );
    r.stop().await.unwrap();
    assert!(stored_registry(&url, "Bramble").await.is_none());
    assert!(stored_registry(&url, "Anvil").await.is_some());
}

/// An approved description and a saved registry are read by the login gate; a pending one
/// stays hidden. Both survive a stop and start on the same database.
#[tokio::test]
async fn plus_records_survive_a_restart() {
    const APPROVED: &str = "Approved PLUS prose.";
    const PENDING: &str = "Pending PLUS prose.";
    let (_t, url) = common::seeded(&[]).await;
    let aster = seed_account(&url, "aster", Role::Player).await;
    seed_character(&url, aster, "aster", "Aster", room(), 1_000, 0).await;
    seed_description(&url, aster, APPROVED, true).await;
    seed_registry(&url, "Aster", "Born in Highport", 42).await;
    let pending = seed_account(&url, "pending", Role::Player).await;
    seed_character(&url, pending, "pending", "Pending", room(), 1_000, 0).await;
    seed_description(&url, pending, PENDING, false).await;

    for pass in 0..2 {
        let r = start(&url).await;
        let mut a = TelnetClient::connect(r.telnet_addr)
            .await
            .unwrap()
            .with_naws(79, 24);
        login_to_menu(&mut a, "aster", PASSWORD).await;
        enter_realm(&mut a).await;
        a.send_line("LOOK Aster").await.unwrap();
        let own = a.until(PROMPT, WAIT).await.unwrap();
        assert!(own.plain.contains(APPROVED), "pass {pass}: {}", own.plain);
        a.send_line("MUDREG Aster").await.unwrap();
        let card = a.until(PROMPT, WAIT).await.unwrap();
        assert!(
            card.plain.contains("Born in Highport"),
            "pass {pass}: {}",
            card.plain
        );
        assert!(
            card.plain.contains("Age: 42"),
            "pass {pass}: {}",
            card.plain
        );

        let mut p = TelnetClient::connect(r.telnet_addr)
            .await
            .unwrap()
            .with_naws(79, 24);
        login_to_menu(&mut p, "pending", PASSWORD).await;
        enter_realm(&mut p).await;
        p.send_line("LOOK Pending").await.unwrap();
        let hidden = p.until(PROMPT, WAIT).await.unwrap();
        assert!(
            !hidden.plain.contains(PENDING),
            "pass {pass}: {}",
            hidden.plain
        );
        r.stop().await.unwrap();
    }
    let approved = stored_description(&url, aster).await.expect("approved");
    assert!(approved.approved);
    assert_eq!(approved.text, APPROVED);
    let pending = stored_description(&url, pending).await.expect("pending");
    assert!(!pending.approved);
    assert_eq!(pending.text, PENDING);
}

/// The life purchase refusals: the cap, the copper, a zero price and `buy_life = false`.
#[tokio::test]
async fn life_purchase_refusals_over_socket() {
    let (_t, url) = common::seeded(&[]).await;
    let capped = seed_account(&url, "capped", Role::Player).await;
    seed_character(&url, capped, "capped", "Capped", room(), 50_000, 9).await;
    let poor = seed_account(&url, "poor", Role::Player).await;
    seed_character(&url, poor, "poor", "Poor", room(), 5_000, 0).await;
    let freebie = seed_account(&url, "freebie", Role::Player).await;
    seed_character(&url, freebie, "freebie", "Freebie", room(), 0, 0).await;
    let nobuy = seed_account(&url, "nobuy", Role::Player).await;
    seed_character(&url, nobuy, "nobuy", "NoBuy", room(), 50_000, 0).await;

    // the default price: the cap first, then the copper
    let r = start_with(&url, |cfg| cfg.game.plus.buy_life = true).await;
    let mut c = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut c, "capped").await;
    c.send_line("L").await.unwrap();
    let price = c
        .until("Are you sure that you wish to continue?", WAIT)
        .await
        .unwrap();
    assert!(price.plain.contains("10000"), "{}", price.plain);
    c.send_line("Y").await.unwrap();
    let capped_msg = c.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        capped_msg
            .plain
            .contains("You may not purchase any more lives."),
        "{}",
        capped_msg.plain
    );
    let mut p = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut p, "poor").await;
    p.send_line("L").await.unwrap();
    p.until("Are you sure that you wish to continue?", WAIT)
        .await
        .unwrap();
    p.send_line("Y").await.unwrap();
    let poor_msg = p.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        poor_msg
            .plain
            .contains("You cannot afford to purchase a life right now!"),
        "{}",
        poor_msg.plain
    );
    r.stop().await.unwrap();
    assert_eq!(stored_record(&url, capped).await.lives, 9);
    assert_eq!(stored_record(&url, poor).await.coins.copper, 5_000);

    // a zero price is a free life
    let r = start_with(&url, |cfg| {
        cfg.game.plus.buy_life = true;
        cfg.game.plus.life_copper = 0;
    })
    .await;
    let mut f = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    plus_menu(&mut f, "freebie").await;
    f.send_line("L").await.unwrap();
    let free_price = f
        .until("Are you sure that you wish to continue?", WAIT)
        .await
        .unwrap();
    assert!(free_price.plain.contains("0"), "{}", free_price.plain);
    f.send_line("Y").await.unwrap();
    let bought = f.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        bought
            .plain
            .contains("You have purchased an additional life for your character."),
        "{}",
        bought.plain
    );
    r.stop().await.unwrap();
    let free = stored_record(&url, freebie).await;
    assert_eq!(free.lives, 1);
    assert_eq!(free.coins.copper, 0);

    // buy_life false hides the option and refuses L
    let r = start_with(&url, |cfg| cfg.game.plus.buy_life = false).await;
    let mut n = TelnetClient::connect(r.telnet_addr)
        .await
        .unwrap()
        .with_naws(79, 24);
    let menu = plus_menu(&mut n, "nobuy").await;
    assert!(!menu.contains("Purchase an additional Life"), "{menu}");
    n.send_line("L").await.unwrap();
    let refused = n.until(r"\[MUDENT\]:", WAIT).await.unwrap();
    assert!(
        refused.plain.contains("Invalid Entry!"),
        "{}",
        refused.plain
    );
    r.stop().await.unwrap();
}
