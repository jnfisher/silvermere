//! Permanent-deletion cleanup through the real store: the gang and bank-book changes made
//! by `profile::retire` are persisted before the character row is deleted, and a fresh
//! `World::load` cannot bring the old balance back.
//!
//! The `deletion-cleanup` capture and differential scenario pin the original's behaviour
//! on the same two deleting paths.

use crate::common;

use std::sync::Arc;
use std::time::Instant;

use silvermere::bridge::load_snapshot;
use silvermere::store::{self, Job};
use silvermere_db::repo::accounts::Account;
use silvermere_db::{Db, TestDb};
use silvermere_engine::commands::bank::BankBooks;
use silvermere_engine::{
    AccountRef, Caps, Engine, EngineOutput, PersistRequest, PlayerSession, SeededRng, SessionId,
    SystemClock, World,
};
use silvermere_types::config::GameConfig;
use silvermere_types::enums::{InGame, SessionState};
use silvermere_types::flags::{GangFlags, PlayerStatus};
use silvermere_types::ids::{AccountId, ShopNo};
use silvermere_types::records::{BankBook, Gang};

const WOLVES: &str = "Wolves";
const WOLVES_KEY: &str = "WOLVES";
const BANK: ShopNo = ShopNo(7);
const BANK2: ShopNo = ShopNo(9);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    LastLife,
    Reroll,
}

/// A stored character (leader of Wolves) with one life for the last-life death, or the
/// suicide flag for the deleting reroll, and two bank books (one at zero). Returns the
/// database, account, loaded world and session id.
async fn setup(trigger: Trigger) -> (TestDb, AccountId, World, SessionId) {
    let t = TestDb::from_env().await.expect("test database");
    common::seed(t.db(), &[]).await;
    let db = t.db().clone();
    db.gangs()
        .insert(&Gang {
            key: WOLVES_KEY.into(),
            name: WOLVES.into(),
            exp: 0,
            leader: "Ann".into(),
            created: 0,
            members: 1,
            flags: GangFlags::empty(),
            overexp: 0,
            overflows: 0,
        })
        .await
        .unwrap();
    let account = db
        .accounts()
        .insert(&Account::new("ann", "x", jiff::Timestamp::UNIX_EPOCH))
        .await
        .unwrap();
    let mut c = common::stored_character("ANN", "Ann");
    c.gang = WOLVES.into();
    match trigger {
        Trigger::LastLife => {
            c.lives = 1;
            c.hp = -10;
        }
        Trigger::Reroll => c.status.insert(PlayerStatus::SUICIDE),
    }
    db.characters().insert(account, &c).await.unwrap();
    for (bank, balance) in [(BANK, 523), (BANK2, 0)] {
        db.bank_books()
            .put(
                account,
                &BankBook {
                    userid: "ANN".into(),
                    bank,
                    balance,
                    loan: 0,
                },
            )
            .await
            .unwrap();
    }

    let mut world = World::load(
        GameConfig::default(),
        8,
        load_snapshot(&db).await.unwrap(),
        0,
    )
    .unwrap();
    world.config.death_hp = -10;
    let id = world.ids.alloc().unwrap();
    let mut s = PlayerSession::new(id, Caps::default(), Instant::now());
    s.account = Some(AccountRef {
        id: account,
        username: "ANN".into(),
        sysop: false,
        gameop: false,
        sex: b'M',
    });
    s.created = true;
    s.character = Some(c);
    s.state = SessionState::Playing;
    s.ingame = InGame::Realm;
    world.sessions.insert(id, s);
    (t, account, world, id)
}

/// Runs the engine and store until the deletion's persistence requests are committed;
/// returns the cleanup requests it saw.
async fn delete_and_drain(
    db: &Arc<Db>,
    world: World,
    trigger: Trigger,
    id: SessionId,
) -> Vec<PersistRequest> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut engine = Engine::new(world, SystemClock, SeededRng::new(1), tx);
    match trigger {
        Trigger::LastLife => assert_eq!(
            silvermere_engine::combat::check_kill_user(&mut engine.world, id),
            silvermere_engine::combat::KillOutcome::Deleted
        ),
        Trigger::Reroll => {
            let today = engine.world.today;
            assert_eq!(
                silvermere_engine::player::suicide::commit_suicide(&mut engine.world, id, today),
                silvermere_engine::player::suicide::Suicide::Deleted
            );
        }
    }
    engine.flush();

    let (persist, worker) =
        silvermere_db::Persist::spawn(db.clone(), silvermere_db::PersistConfig::default());
    let (jobs_tx, jobs_rx) = tokio::sync::mpsc::unbounded_channel();
    let (to_engine, _from_store) = std::sync::mpsc::channel();
    let (flushed, _barriers) = tokio::sync::watch::channel(0u64);
    let store = tokio::spawn(store::run(
        db.clone(),
        persist,
        worker,
        jobs_rx,
        to_engine,
        flushed,
    ));
    let mut requests = Vec::new();
    for o in rx.try_iter() {
        if let EngineOutput::Persist(r) = o {
            if matches!(
                &r,
                PersistRequest::DeleteBankBook { .. }
                    | PersistRequest::DeleteCharacter { .. }
                    | PersistRequest::Gang(_)
            ) {
                requests.push(r.clone());
            }
            jobs_tx.send(Job::Persist(r)).unwrap();
        }
    }
    drop(jobs_tx);
    store.await.unwrap();
    requests
}

/// The cleanup requests came before `DeleteCharacter`, and the store rows and a fresh
/// world load show none of the old state.
async fn assert_clean(t: &TestDb, account: AccountId, requests: &[PersistRequest]) {
    let pos = |bank: ShopNo| {
        requests.iter().position(|p| {
            matches!(
                p,
                PersistRequest::DeleteBankBook { bank: b, .. } if *b == bank
            )
        })
    };
    assert!(pos(BANK).is_some(), "{requests:?}");
    assert!(pos(BANK2).is_some(), "{requests:?}");
    let gang_pos = requests
        .iter()
        .position(|p| matches!(p, PersistRequest::Gang(_)));
    let char_pos = requests
        .iter()
        .position(|p| matches!(p, PersistRequest::DeleteCharacter { .. }));
    assert!(
        gang_pos < pos(BANK) && pos(BANK) < pos(BANK2) && pos(BANK2) < char_pos,
        "gang then bank-book deletes then DeleteCharacter: {requests:?}"
    );

    let db = t.db();
    assert!(
        db.bank_books()
            .for_account(account)
            .await
            .unwrap()
            .is_empty(),
        "all the account's bank books are gone from the store"
    );
    assert!(
        db.characters().by_account(account).await.unwrap().is_none(),
        "the character row is gone"
    );
    let gang = db.gangs().by_name(WOLVES_KEY).await.unwrap().expect("gang");
    assert_eq!(gang.members, 0, "the gang no longer counts the character");
    assert!(
        gang.flags.contains(GangFlags::DISBANDED),
        "the leader disbanded it"
    );

    // A restart reading the world again cannot bring the old balance back.
    let mut world = World::load(
        GameConfig::default(),
        8,
        load_snapshot(db).await.unwrap(),
        0,
    )
    .unwrap();
    assert!(
        world.bank_books.keys().all(|(a, _)| *a != account),
        "no bank book survives a reload"
    );
    assert_eq!(
        world.bank_books.balance_at(account, BANK, 0),
        0,
        "the next character sees no old balance"
    );
    assert!(world.gangs[WOLVES_KEY].flags.contains(GangFlags::DISBANDED));
}

#[tokio::test]
async fn last_life_death_persists_bank_book_and_gang_cleanup() {
    let (t, account, world, id) = setup(Trigger::LastLife).await;
    let requests = delete_and_drain(t.db(), world, Trigger::LastLife, id).await;
    assert_clean(&t, account, &requests).await;
    t.close().await;
}

#[tokio::test]
async fn deleting_reroll_persists_bank_book_and_gang_cleanup() {
    let (t, account, world, id) = setup(Trigger::Reroll).await;
    let requests = delete_and_drain(t.db(), world, Trigger::Reroll, id).await;
    assert_clean(&t, account, &requests).await;
    t.close().await;
}
