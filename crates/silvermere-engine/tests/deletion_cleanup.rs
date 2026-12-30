//! Permanent-deletion cleanup: last-life death and deleting suicide remove the
//! character's gang membership and every bank book of the account, in memory and as
//! persistence requests; non-deleting deaths and suicides leave them alone.
//!
//! The `deletion-cleanup` capture (`tests/captures/deletion-cleanup/`) and differential
//! scenario (`tools/differential/scenarios/deletion-cleanup.json`) pin the original:
//! last-life death and deleting REROLL remove the gang and all the account's bank books,
//! and the next character on the account sees no old balance.

use crate::common;

use std::sync::mpsc::Receiver;

use common::{TestClock, enter, special_rooms, tiny_world};
use silvermere_engine::combat::{KillOutcome, check_kill_user};
use silvermere_engine::player::profile::{self, Retire};
use silvermere_engine::{
    AccountRef, Engine, EngineInput, EngineOutput, PersistRequest, SeededRng, SessionId,
};
use silvermere_types::enums::MessageLevel;
use silvermere_types::flags::{GangFlags, PlayerFlags, PlayerSettings};
use silvermere_types::ids::{AccountId, ShopNo};
use silvermere_types::records::{BankBook, Character, Gang};

const WOLVES: &str = "Wolves";
const WOLVES_KEY: &str = "WOLVES";
const BANK: ShopNo = ShopNo(7);
const BANK2: ShopNo = ShopNo(9);
const BANK3: ShopNo = ShopNo(10);
const TODAY: i64 = 1_760_000_000;

fn account(id: SessionId) -> AccountId {
    AccountId(i64::from(id.0) + 1)
}

struct Harness {
    engine: Engine<TestClock, SeededRng>,
    rx: Receiver<EngineOutput>,
    log: Vec<EngineOutput>,
}

impl Harness {
    fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut engine = Engine::new(tiny_world(8), TestClock::new(), SeededRng::new(7), tx);
        engine.world.config.death_hp = -10;
        Self {
            engine,
            rx,
            log: Vec::new(),
        }
    }

    fn player(&mut self, name: &str) -> SessionId {
        let w = &mut self.engine.world;
        let id = enter(w, name, special_rooms()[0], MessageLevel::High);
        let s = w.session_mut(id).unwrap();
        s.account = Some(AccountRef {
            id: account(id),
            username: name.to_ascii_uppercase(),
            sysop: false,
            gameop: false,
            sex: b'M',
        });
        s.created = true;
        let c = s.character.as_mut().unwrap();
        c.settings |= PlayerSettings::VALIDATED;
        c.version = silvermere_engine::player::PLAYER_VERSION;
        (c.hp, c.maxhp) = (48, 48);
        c.lives = 3;
        c.movedir = -1;
        id
    }

    fn plr(&self, id: SessionId) -> &Character {
        self.engine.world.session(id).unwrap().player().unwrap()
    }

    fn plr_mut(&mut self, id: SessionId) -> &mut Character {
        self.engine
            .world
            .session_mut(id)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
    }

    fn gang(&mut self, leader: &str, members: i16) {
        let key = WOLVES_KEY.to_owned();
        self.engine.world.gangs.insert(
            key.clone(),
            Gang {
                key,
                name: WOLVES.into(),
                exp: 0,
                leader: leader.into(),
                created: 0,
                members,
                flags: GangFlags::empty(),
                overexp: 0,
                overflows: 0,
            },
        );
    }

    fn member(&mut self, id: SessionId) {
        self.plr_mut(id).gang = WOLVES.into();
    }

    fn add_book(&mut self, id: SessionId, bank: ShopNo, balance: u32) {
        let acct = account(id);
        let userid = self.plr(id).userid.clone();
        self.engine.world.bank_books.insert(
            (acct, bank),
            BankBook {
                userid,
                bank,
                balance,
                loan: 0,
            },
        );
    }

    fn add_book_as(&mut self, id: SessionId, bank: ShopNo, balance: u32, userid: &str) {
        let acct = account(id);
        self.engine.world.bank_books.insert(
            (acct, bank),
            BankBook {
                userid: userid.into(),
                bank,
                balance,
                loan: 0,
            },
        );
    }

    fn pump(&mut self) {
        while let Ok(o) = self.rx.try_recv() {
            self.log.push(o);
        }
    }

    fn flush(&mut self) {
        self.engine.flush();
        self.pump();
    }

    fn line(&mut self, id: SessionId, text: &str) {
        self.engine.handle(EngineInput::Line {
            id,
            text: text.into(),
        });
        self.pump();
    }

    fn persisted(&self) -> Vec<PersistRequest> {
        self.log
            .iter()
            .filter_map(|o| match o {
                EngineOutput::Persist(p) => Some(p.clone()),
                _ => None,
            })
            .collect()
    }

    fn cleanup_requests(&self) -> Vec<String> {
        self.persisted()
            .into_iter()
            .filter_map(|p| match p {
                PersistRequest::EvilPoints { .. } => Some("EvilPoints".to_owned()),
                PersistRequest::Profile { .. } => Some("Profile".to_owned()),
                PersistRequest::Gang(g) => Some(format!(
                    "Gang({} {} disbanded={})",
                    g.key,
                    g.members,
                    g.flags.contains(GangFlags::DISBANDED)
                )),
                PersistRequest::DeleteBankBook { account, bank } => {
                    Some(format!("DeleteBankBook({} {})", account.0, bank.0))
                }
                PersistRequest::DeleteCharacter { account } => {
                    Some(format!("DeleteCharacter({})", account.0))
                }
                _ => None,
            })
            .collect()
    }

    fn books(&self, id: SessionId) -> Vec<(ShopNo, u32)> {
        let acct = account(id);
        self.engine
            .world
            .bank_books
            .iter()
            .filter(|((a, _), _)| *a == acct)
            .map(|((_, bank), book)| (*bank, book.balance))
            .collect()
    }
}

#[test]
fn last_life_death_removes_gang_and_all_bank_books() {
    let mut h = Harness::new();
    let ann = h.player("Ann");
    let bob = h.player("Bob");
    let (acct, bob_acct) = (account(ann), account(bob));
    h.gang("Bob", 2);
    h.member(ann);
    h.member(bob);
    h.add_book(ann, BANK, 523);
    h.add_book(ann, BANK2, 41);
    h.add_book(ann, BANK3, 0);
    // every book of the account, whatever user-id it holds
    h.add_book_as(ann, ShopNo(11), 17, "ANCIENT");
    // another account's book is not touched
    h.add_book(bob, BANK, 999);

    h.plr_mut(ann).lives = 1;
    h.plr_mut(ann).hp = -10;
    assert_eq!(
        check_kill_user(&mut h.engine.world, ann),
        KillOutcome::Deleted
    );
    h.flush();

    assert!(h.engine.world.session(ann).unwrap().character.is_none());
    let gang = &h.engine.world.gangs[WOLVES_KEY];
    assert_eq!(gang.members, 1);
    assert!(!gang.flags.contains(GangFlags::DISBANDED));
    assert_eq!(h.plr(bob).gang, WOLVES);
    assert!(h.books(ann).is_empty());
    assert_eq!(h.books(bob), vec![(BANK, 999)]);

    let cleanup = h.cleanup_requests();
    assert_eq!(
        cleanup,
        vec![
            "EvilPoints".to_owned(),
            "Profile".to_owned(),
            format!("Gang({WOLVES_KEY} 1 disbanded=false)"),
            format!("DeleteBankBook({} {})", acct.0, BANK.0),
            format!("DeleteBankBook({} {})", acct.0, BANK2.0),
            format!("DeleteBankBook({} {})", acct.0, BANK3.0),
            format!("DeleteBankBook({} {})", acct.0, 11),
            format!("DeleteCharacter({})", acct.0),
        ]
    );
    assert!(!h.persisted().iter().any(|p| matches!(
        p,
        PersistRequest::DeleteBankBook { account, .. } if *account == bob_acct
    )));
    // what a new character on the account would read
    assert_eq!(
        silvermere_engine::commands::bank::BankBooks::balance_at(
            &mut h.engine.world.bank_books,
            acct,
            BANK,
            0
        ),
        0
    );
}

#[test]
fn leader_last_life_death_disbands_and_clears_other_online_members() {
    let mut h = Harness::new();
    let ann = h.player("Ann");
    let bob = h.player("Bob");
    let acct = account(ann);
    h.gang("Ann", 2);
    h.member(ann);
    h.member(bob);
    h.plr_mut(bob).flags.insert(PlayerFlags::LIEUTENANT);
    h.add_book(ann, BANK, 77);

    h.plr_mut(ann).lives = 1;
    h.plr_mut(ann).hp = -10;
    assert_eq!(
        check_kill_user(&mut h.engine.world, ann),
        KillOutcome::Deleted
    );
    h.flush();

    let gang = &h.engine.world.gangs[WOLVES_KEY];
    assert_eq!(gang.members, 0);
    assert!(gang.flags.contains(GangFlags::DISBANDED));
    assert!(h.plr(bob).gang.is_empty());
    assert!(!h.plr(bob).flags.contains(PlayerFlags::LIEUTENANT));
    assert!(h.books(ann).is_empty());
    let cleanup = h.cleanup_requests();
    assert_eq!(
        cleanup,
        vec![
            "EvilPoints".to_owned(),
            "Profile".to_owned(),
            format!("Gang({WOLVES_KEY} 0 disbanded=true)"),
            format!("DeleteBankBook({} {})", acct.0, BANK.0),
            format!("DeleteCharacter({})", acct.0),
        ]
    );
}

#[test]
fn deleting_suicides_remove_gang_and_bank_books() {
    for cmd in ["suicide", "suicide now", "reroll"] {
        let mut h = Harness::new();
        let ann = h.player("Ann");
        let bob = h.player("Bob");
        let acct = account(ann);
        h.gang("Bob", 2);
        h.member(ann);
        h.member(bob);
        h.add_book(ann, BANK, 123);
        h.add_book(ann, BANK2, 0);
        if cmd == "suicide" {
            h.plr_mut(ann).lives = 1;
        }
        h.line(ann, cmd);

        assert!(
            h.engine.world.session(ann).unwrap().character.is_none(),
            "{cmd}"
        );
        let gang = &h.engine.world.gangs[WOLVES_KEY];
        assert_eq!(gang.members, 1, "{cmd}");
        assert!(!gang.flags.contains(GangFlags::DISBANDED), "{cmd}");
        assert!(h.books(ann).is_empty(), "{cmd}");
        let cleanup = h.cleanup_requests();
        assert_eq!(
            cleanup,
            vec![
                format!("Gang({WOLVES_KEY} 1 disbanded=false)"),
                "EvilPoints".to_owned(),
                "Profile".to_owned(),
                format!("DeleteBankBook({} {})", acct.0, BANK.0),
                format!("DeleteBankBook({} {})", acct.0, BANK2.0),
                format!("DeleteCharacter({})", acct.0),
            ],
            "{cmd}"
        );
    }
}

#[test]
fn deleting_suicide_with_no_books_emits_no_bank_delete() {
    let mut h = Harness::new();
    let ann = h.player("Ann");
    h.line(ann, "reroll");
    assert!(
        !h.persisted()
            .iter()
            .any(|p| matches!(p, PersistRequest::DeleteBankBook { .. }))
    );
}

#[test]
fn non_deleting_death_keeps_gang_and_bank_books() {
    let mut h = Harness::new();
    let ann = h.player("Ann");
    h.gang("Ann", 1);
    h.member(ann);
    h.add_book(ann, BANK, 250);
    h.plr_mut(ann).lives = 2;
    h.plr_mut(ann).hp = -10;
    assert_eq!(
        check_kill_user(&mut h.engine.world, ann),
        KillOutcome::Reborn
    );
    h.flush();

    let gang = &h.engine.world.gangs[WOLVES_KEY];
    assert_eq!(gang.members, 1);
    assert_eq!(h.plr(ann).gang, WOLVES);
    assert_eq!(h.books(ann), vec![(BANK, 250)]);
    assert!(!h.cleanup_requests().iter().any(|r| r.starts_with("Delete")));
}

#[test]
fn non_deleting_suicide_keeps_gang_and_bank_books() {
    let mut h = Harness::new();
    let ann = h.player("Ann");
    h.gang("Ann", 1);
    h.member(ann);
    h.add_book(ann, BANK, 250);
    h.plr_mut(ann).lives = 2;
    h.line(ann, "suicide");

    assert_eq!(h.plr(ann).lives, 1);
    let gang = &h.engine.world.gangs[WOLVES_KEY];
    assert_eq!(gang.members, 1);
    assert_eq!(h.plr(ann).gang, WOLVES);
    assert_eq!(h.books(ann), vec![(BANK, 250)]);
    assert!(!h.persisted().iter().any(|p| matches!(
        p,
        PersistRequest::DeleteBankBook { .. } | PersistRequest::DeleteCharacter { .. }
    )));
}

#[test]
fn retire_without_gang_or_books_emits_no_extra_requests() {
    let mut h = Harness::new();
    let ann = h.player("Ann");
    profile::retire(&mut h.engine.world, ann, TODAY, Retire::LastLife);
    h.flush();
    let p = h.persisted();
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(matches!(p[0], PersistRequest::EvilPoints { .. }));
    assert!(matches!(p[1], PersistRequest::Profile { .. }));
    assert!(matches!(p[2], PersistRequest::DeleteCharacter { .. }));
}
