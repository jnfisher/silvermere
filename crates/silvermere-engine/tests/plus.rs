//! MajorMUD Plus: the `*` menu, the description menu and the editor, end to end on the
//! engine. The long screens are the package placeholders here; the add-on's text itself is
//! covered by `silvermere-text`'s package tests.

use crate::common;

use std::sync::mpsc::Receiver;

use common::{TestClock, test_config};
use silvermere_engine::player_session::{AccountRef, Caps};
use silvermere_engine::state::login::Login;
use silvermere_engine::{
    ConnId, Engine, EngineInput, EngineOutput, PersistRequest, SeededRng, SessionId, World,
    clear_player,
};
use silvermere_types::enums::{PlusStep, SessionState};
use silvermere_types::ids::{AccountId, ClassNo, MapId, RaceNo, RoomId};

struct Harness {
    engine: Engine<TestClock, SeededRng>,
    _clock: TestClock,
    rx: Receiver<EngineOutput>,
    log: Vec<EngineOutput>,
    id: SessionId,
}

impl Harness {
    fn new(edit: impl FnOnce(&mut World)) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let clock = TestClock::new();
        common::install_text();
        let mut world =
            World::load(test_config(), 8, common::tiny_snapshot()).expect("world loads");
        edit(&mut world);
        let mut engine = Engine::new(world, clock.clone(), SeededRng::new(7), tx);
        engine.handle(EngineInput::Connected {
            conn: ConnId(1),
            caps: Caps::default(),
        });
        let id = engine
            .world
            .sessions
            .keys()
            .next()
            .copied()
            .expect("a session");
        let mut character = clear_player();
        character.userid = "TESTER".into();
        character.firstname = "Tester".into();
        character.map = MapId(1);
        character.room = RoomId(2140);
        character.class = ClassNo(1);
        character.race = RaceNo(1);
        character.sex = b'M';
        character.coins.copper = 50_000;
        engine.handle(EngineInput::LoggedIn {
            id,
            login: Box::new(Login {
                account: AccountRef {
                    id: AccountId(1),
                    username: "Tester".into(),
                    sysop: false,
                    gameop: false,
                    sex: b'M',
                },
                character: Some(Box::new(character)),
                profile: None,
                evil_points: None,
                description: None,
                may_gossip: true,
                may_auction: true,
                sysop_keys: silvermere_engine::commands::sysop::Keys::empty(),
                peer: None,
                sanctions: Default::default(),
            }),
        });
        engine.handle(EngineInput::Line {
            id,
            text: "M".into(),
        });
        let mut h = Self {
            engine,
            _clock: clock,
            rx,
            log: Vec::new(),
            id,
        };
        h.pump();
        h
    }

    fn pump(&mut self) {
        while let Ok(o) = self.rx.try_recv() {
            self.log.push(o);
        }
    }

    fn line(&mut self, text: &str) {
        self.engine.handle(EngineInput::Line {
            id: self.id,
            text: text.into(),
        });
        self.pump();
    }

    fn key(&mut self, byte: u8) {
        self.engine.handle(EngineInput::Key { id: self.id, byte });
        self.pump();
    }

    fn text(&self) -> String {
        self.log
            .iter()
            .filter_map(|o| match o {
                EngineOutput::Write { id, bytes } if *id == self.id => Some(bytes.as_slice()),
                _ => None,
            })
            .flatten()
            .map(|&b| char::from(b))
            .collect()
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn text_since(&self, mark: usize) -> String {
        self.log[mark..]
            .iter()
            .filter_map(|o| match o {
                EngineOutput::Write { id, bytes } if *id == self.id => Some(bytes.as_slice()),
                _ => None,
            })
            .flatten()
            .map(|&b| char::from(b))
            .collect()
    }

    fn state(&self) -> Option<SessionState> {
        self.engine.world.session(self.id).map(|s| s.state)
    }

    fn description(&self) -> Option<silvermere_types::records::Description> {
        self.engine
            .world
            .session(self.id)
            .and_then(|s| s.description.clone())
    }

    fn editor_text(&self) -> String {
        self.engine
            .world
            .session(self.id)
            .and_then(|s| s.desc_editor.as_ref())
            .map(|e| e.text())
            .unwrap_or_default()
    }

    fn saved_description(&self) -> Option<(AccountId, silvermere_types::records::Description)> {
        self.log.iter().rev().find_map(|o| match o {
            EngineOutput::Persist(PersistRequest::Description { account, record }) => {
                Some((*account, (**record).clone()))
            }
            _ => None,
        })
    }

    fn keys(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.key(b);
        }
    }
}

#[test]
fn star_and_any_star_word_open_the_plus_menu() {
    let mut h = Harness::new(|_| {});
    let mark = h.mark();
    h.line("*junk");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    let out = h.text_since(mark);
    assert!(
        out.contains("MajorMUD Plus Extensions")
            || out.contains("MajorMUD Plus text is not installed")
    );
    assert!(out.contains("MUDENT"));
    let mark = h.mark();
    h.line("X");
    assert_eq!(h.state(), Some(SessionState::MainMenu));
    assert!(h.text_since(mark).contains("MAJORMUD"));
}

#[test]
fn the_star_line_is_absent_without_the_add_on() {
    let mut h = Harness::new(|w| w.config.addons = vec!["none".into()]);
    let mark = h.mark();
    h.line("*");
    assert_eq!(h.state(), Some(SessionState::MainMenu));
    let out = h.text_since(mark);
    assert!(!out.contains("MajorMUD Plus Extensions"));
    assert!(out.contains("Invalid Option"));
}

// `A` is the add-on's unadvertised placeholder: anyone without the sysop role just gets the
// Plus menu again (the 2026-12-06 MBBS v10 Plus recording).
#[test]
fn a_non_sysop_repaints_the_menu() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    let mark = h.mark();
    h.line("A");
    let out = h.text_since(mark);
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    assert!(out.contains("MUDENT"));
    assert!(!out.contains("Not implemented yet."));
    assert!(!out.contains("Invalid Entry!"));
}

#[test]
fn a_saved_description_is_stored_and_shown() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = false;
        w.config.plus.desclen = 6;
    });
    h.line("*");
    h.line("D");
    h.line("D");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionEditor))
    );
    h.line("A tall traveller.");
    h.line(".");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionMenu))
    );
    assert_eq!(h.description().unwrap().text, "A tall traveller.");
    let (account, saved) = h
        .saved_description()
        .expect("the store got the description");
    assert_eq!(account, AccountId(1));
    assert_eq!(saved.text, "A tall traveller.");
    assert!(saved.approved);
}

// The line fallback's commands are whole lines: prose that starts with the same letter is
// description text, not the save (X) or abort (Q) command.
#[test]
fn a_line_beginning_with_a_command_letter_is_text() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("Xavier is my home.");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionEditor)),
        "X must not save a line of prose"
    );
    assert_eq!(h.editor_text(), "Xavier is my home.");

    h.line(".");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionMenu))
    );
    assert_eq!(h.description().unwrap().text, "Xavier is my home.");
}

#[test]
fn a_line_beginning_with_q_does_not_abort_the_editor() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("Quiet and tall.");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionEditor)),
        "Q must not abort on a line of prose"
    );
    assert_eq!(h.editor_text(), "Quiet and tall.");

    h.line("Q");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionMenu))
    );
    assert!(h.description().is_none());
}

#[test]
fn the_full_screen_editor_saves_with_ctrl_g() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = false;
        w.config.plus.desclen = 6;
    });
    h.line("*");
    h.line("D");
    h.line("D");
    let out = h.text();
    assert!(out.contains("Ctrl-G Save   Ctrl-O Abort"));
    h.keys(b"Hello");
    h.key(0x07);
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionMenu))
    );
    assert_eq!(h.description().unwrap().text, "Hello");
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::SetCharMode { id, on: false } if *id == h.id
    )));
}

#[test]
fn an_unapproved_description_is_stored_and_warned_about() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = true;
        w.config.plus.desclen = 3;
    });
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("Pending words.");
    h.line(".");
    let saved = h.saved_description().expect("stored");
    assert!(!saved.1.approved);
    let out = h.text_since(0);
    assert!(out.contains("This description has not been approved yet."));
}

#[test]
fn an_empty_save_deletes_the_description() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = false;
        w.config.plus.desclen = 2;
    });
    h.line("*");
    h.line("D");
    h.line("D");
    h.line(".");
    assert!(h.description().is_none());
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::Persist(PersistRequest::DeleteDescription { .. })
    )));
}

#[test]
fn look_shows_only_an_approved_description() {
    let (mut engine, _clock, rx) = common::engine(8);
    let shown = common::enter(
        &mut engine.world,
        "Tester",
        2140,
        silvermere_types::enums::MessageLevel::High,
    );
    let to = common::enter(
        &mut engine.world,
        "Watcher",
        2140,
        silvermere_types::enums::MessageLevel::High,
    );
    let record = |approved| silvermere_types::records::Description {
        text: "A tall traveller.".into(),
        approved,
        updated: 0,
    };
    engine.world.session_mut(shown).unwrap().description = Some(record(false));
    engine.handle(EngineInput::Custom {
        session: Some(to),
        run: Box::new(move |w| {
            silvermere_engine::display::describe::display_user_desc(w, shown, to)
        }),
    });
    let hidden: Vec<u8> = common::drain(&rx)
        .iter()
        .filter_map(|o| match o {
            EngineOutput::Write { id, bytes } if *id == to => Some(bytes.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!String::from_utf8_lossy(&hidden).contains("A tall traveller."));

    engine.world.session_mut(shown).unwrap().description = Some(record(true));
    engine.handle(EngineInput::Custom {
        session: Some(to),
        run: Box::new(move |w| {
            silvermere_engine::display::describe::display_user_desc(w, shown, to)
        }),
    });
    let seen: Vec<u8> = common::drain(&rx)
        .iter()
        .filter_map(|o| match o {
            EngineOutput::Write { id, bytes } if *id == to => Some(bytes.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(String::from_utf8_lossy(&seen).contains("A tall traveller."));
}
