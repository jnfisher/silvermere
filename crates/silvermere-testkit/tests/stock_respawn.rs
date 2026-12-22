//! Issue #85: the high druid (known monster 122, the specific monster of 7:142 Large
//! Clearing, Stone Altar) does not come back after it is killed and its wait has passed.
//!
//! The restart is the startup wall-clock bug. `go arch` is checked against the original
//! under MBBSEmu: the script teleport does not create the specific monster either, while
//! walking into the room through an exit does. A control shows the entry check itself
//! makes the high druid once the wait has passed.

use crate::common;

use std::time::Duration;

use common::*;
use silvermere_engine::combat::check_kill_monster;
use silvermere_engine::movement::move_user::user_allowed_in_room;
use silvermere_testkit::TestClock;
use silvermere_types::enums::RoomType;
use silvermere_types::ids::{MonsterNo, RoomKey};

const HIGH_DRUID: i32 = 122;
const ALTAR: (u32, u32) = (7, 142);
/// A Thornwalled Path room whose command text is 5001 (`go arch` -> `teleport 142 7`).
const ARCH_ROOM: (u32, u32) = (7, 141);
const WAIT: Duration = Duration::from_secs(48 * 3600);

async fn here(r: &silvermere::Running, (map, room): (u32, u32), monster: i32) -> usize {
    on_world(r, move |w| {
        w.room_state[&RoomKey::new(map, room)]
            .monsters
            .iter()
            .filter(|m| m.0 != 0)
            .filter_map(|m| w.active_monsters.by_number(*m))
            .filter(|a| a.knownnum == MonsterNo(monster))
            .count()
    })
    .await
}

async fn kill_high_druid(r: &silvermere::Running) {
    on_world(r, |w| {
        let a = w
            .active_monsters
            .values_mut()
            .find(|a| {
                a.knownnum == MonsterNo(HIGH_DRUID) && a.map.0 == ALTAR.0 && a.room.0 == ALTAR.1
            })
            .expect("the high druid in 7:142");
        a.hp = 0;
        let n = a.number;
        assert!(check_kill_monster(w, n, None));
    })
    .await;
}

async fn hero(
    r: &silvermere::Running,
    url: &str,
    name: &str,
    (map, room): (u32, u32),
) -> silvermere_testkit::TelnetClient {
    let c = new_character(r, url, name, 1, &[]).await;
    place(r, name, map, room).await;
    c
}

/// Original MBBSEmu behavior: `go arch` (the script teleport) does not create the high
/// druid, even after its wait has passed, while walking into the room does.
#[tokio::test(flavor = "multi_thread")]
async fn go_arch_does_not_create_high_druid_matching_mbbse_original() {
    let db = stock_db();
    let clock = TestClock::new();
    let r = start_as_served_with_clock(&db.url, 85, clock.clone()).await;
    assert_eq!(
        here(&r, ALTAR, HIGH_DRUID).await,
        1,
        "the high druid is in 7:142 at a fresh start"
    );
    let mut c = hero(&r, &db.url, "Arch", ARCH_ROOM).await;
    kill_high_druid(&r).await;
    assert_eq!(here(&r, ALTAR, HIGH_DRUID).await, 0);

    clock.advance(WAIT);
    let out = cmd(&mut c, "go arch").await;
    assert_eq!(
        room_of(&r, "Arch").await,
        ALTAR.1,
        "`go arch` should teleport to 7:142:\n{out}"
    );
    assert_eq!(
        here(&r, ALTAR, HIGH_DRUID).await,
        0,
        "the script teleport does not create the high druid (as under MBBSEmu):\n{out}"
    );
    r.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn high_druid_returns_after_restart_once_wait_has_passed() {
    let db = stock_db();
    let clock = TestClock::new();
    let r = start_as_served_with_clock(&db.url, 86, clock.clone()).await;
    assert_eq!(here(&r, ALTAR, HIGH_DRUID).await, 1);
    kill_high_druid(&r).await;
    assert_eq!(here(&r, ALTAR, HIGH_DRUID).await, 0);
    assert!(r.settle(WAIT).await, "the kill's writes are committed");
    r.stop().await.unwrap();

    clock.advance(WAIT);
    let r = start_as_served_with_clock(&db.url, 87, clock.clone()).await;
    assert_eq!(
        here(&r, ALTAR, HIGH_DRUID).await,
        1,
        "the high druid should return at the restart after its wait"
    );
    r.stop().await.unwrap();
}

/// Control: once the wall clock is past the wait, the entry check itself makes the
/// high druid. This isolates the two failing paths above to the missing calls.
#[tokio::test(flavor = "multi_thread")]
async fn direct_entry_check_makes_high_druid_after_wait() {
    let db = stock_db();
    let clock = TestClock::new();
    let r = start_as_served_with_clock(&db.url, 88, clock.clone()).await;
    let _c = hero(&r, &db.url, "Check", ARCH_ROOM).await;
    kill_high_druid(&r).await;
    assert_eq!(here(&r, ALTAR, HIGH_DRUID).await, 0);

    clock.advance(WAIT);
    on_world(&r, |w| {
        let id = session_of(w, "Check");
        assert!(user_allowed_in_room(
            w,
            id,
            RoomKey::new(ALTAR.0, ALTAR.1),
            RoomType::Normal,
            false
        ));
    })
    .await;
    assert_eq!(here(&r, ALTAR, HIGH_DRUID).await, 1);
    r.stop().await.unwrap();
}
