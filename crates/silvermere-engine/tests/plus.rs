//! MajorMUD Plus: the `*` menu, the description menu and the editor, end to end on the
//! engine. The long screens are the stock package's `WCCMMPLS.MSG`, installed with the rest of
//! the game's text; the add-on's text itself is covered by `silvermere-text`'s package tests.

use crate::common;

use std::sync::mpsc::Receiver;

use common::{TestClock, test_config};
use silvermere_engine::player_session::{AccountRef, Caps};
use silvermere_engine::state::login::Login;
use silvermere_engine::{
    ConnId, Engine, EngineInput, EngineOutput, PersistRequest, SeededRng, SessionId, World,
    clear_player,
};
use silvermere_types::enums::{NewCharStep, PlusStep, SessionState};
use silvermere_types::ids::{AccountId, ClassNo, MapId, RaceNo, RoomId};
use silvermere_types::records::Registry;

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
            World::load(test_config(), 8, common::tiny_snapshot(), 0).expect("world loads");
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
                registry: None,
                registry_loaded: true,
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

    /// A terminal too small for the full-screen editor, so the line fallback runs.
    fn line_mode_terminal(&mut self) {
        if let Some(s) = self.engine.world.session_mut(self.id) {
            s.caps.rows = 10;
        }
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

    fn bytes_since(&self, mark: usize) -> Vec<u8> {
        self.log[mark..]
            .iter()
            .filter_map(|o| match o {
                EngineOutput::Write { id, bytes } if *id == self.id => Some(bytes.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect()
    }

    fn state(&self) -> Option<SessionState> {
        self.engine.world.session(self.id).map(|s| s.state)
    }

    /// The number of the latest registry load request, which its answer must carry.
    fn load_seq(&self) -> u64 {
        self.engine
            .world
            .session(self.id)
            .map_or(0, |s| s.registry_load_seq)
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
        out.contains("1.0e-WG3NT"),
        "the Plus menu with its version: {out}"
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

// silvermere's own: the line fallback has no key bar, so it says how to finish
#[test]
fn the_line_fallback_says_how_to_save_and_quit() {
    let mut h = Harness::new(|_| {});
    h.line_mode_terminal();
    h.line("*");
    h.line("D");
    let mark = h.mark();
    h.line("D");
    let shown = h.text_since(mark);
    assert!(
        shown.contains("Enter up to 6 lines of up to 80 characters."),
        "{shown:?}"
    );
    assert!(
        shown.contains("A line with just . or X saves; Q quits without saving."),
        "{shown:?}"
    );
    assert!(shown.ends_with(':'), "{shown:?}");
}

// silvermere's own: a fallback save keeps only the lines typed, not the old text's rows below
// them, which the editor printed but the player never saw as part of the edit
#[test]
fn a_line_fallback_save_drops_the_old_rows_below() {
    let mut h = Harness::new(|_| {});
    h.line_mode_terminal();
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("Old one.");
    h.line("Old two.");
    h.line("Old three.");
    h.line(".");
    assert_eq!(
        h.description().unwrap().text,
        "Old one.\nOld two.\nOld three."
    );

    h.line("D");
    h.line("New one.");
    h.line("X");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionMenu))
    );
    assert_eq!(h.description().unwrap().text, "New one.");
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

impl Harness {
    fn sysop(edit: impl FnOnce(&mut World)) -> Self {
        let mut h = Self::new(edit);
        h.engine.world.session_mut(h.id).unwrap().flags.sysop = true;
        h
    }

    fn custom(&mut self, run: impl FnOnce(&mut World) + Send + 'static) {
        self.engine.handle(EngineInput::Custom {
            session: Some(self.id),
            run: Box::new(run),
        });
        self.pump();
    }

    fn copper(&self) -> u32 {
        self.engine
            .world
            .session(self.id)
            .and_then(|s| s.character.as_ref())
            .map_or(0, |c| c.coins.copper)
    }

    fn lives(&self) -> i16 {
        self.engine
            .world
            .session(self.id)
            .and_then(|s| s.character.as_ref())
            .map_or(0, |c| c.lives)
    }

    fn set_lives(&mut self, lives: i16) {
        if let Some(c) = self
            .engine
            .world
            .session_mut(self.id)
            .unwrap()
            .character
            .as_mut()
        {
            c.lives = lives;
        }
    }

    fn set_copper(&mut self, copper: u32) {
        if let Some(c) = self
            .engine
            .world
            .session_mut(self.id)
            .unwrap()
            .character
            .as_mut()
        {
            c.coins.copper = copper;
        }
    }

    fn saved_characters(&self) -> usize {
        self.log
            .iter()
            .filter(|o| matches!(o, EngineOutput::Persist(PersistRequest::Character { .. })))
            .count()
    }

    fn set_description(&mut self, text: &str, approved: bool) {
        self.engine.world.session_mut(self.id).unwrap().description =
            Some(silvermere_types::records::Description {
                text: text.into(),
                approved,
                updated: 0,
            });
    }

    fn registry(&self) -> Option<Registry> {
        self.engine
            .world
            .session(self.id)
            .and_then(|s| s.registry.clone())
    }

    fn saved_registry(&self) -> Option<(String, Registry)> {
        self.log.iter().rev().find_map(|o| match o {
            EngineOutput::Persist(PersistRequest::Registry { firstname, record }) => {
                Some((firstname.clone(), (**record).clone()))
            }
            _ => None,
        })
    }

    fn online_target(&mut self, account: AccountId, username: &str) -> SessionId {
        let id = common::enter(
            &mut self.engine.world,
            username,
            2140,
            silvermere_types::enums::MessageLevel::High,
        );
        {
            let s = self.engine.world.session_mut(id).unwrap();
            s.account = Some(AccountRef {
                id: account,
                username: username.into(),
                sysop: false,
                gameop: false,
                sex: b'M',
            });
        }
        id
    }
}

#[test]
fn approve_and_delete_answer_even_without_a_record() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    h.line("A");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(w, id, "Nobody", None)
    });
    assert!(h.text_since(mark).contains("Done."));
    assert!(
        !h.log
            .iter()
            .any(|o| matches!(o, EngineOutput::Persist(PersistRequest::Description { .. })))
    );

    h.line("D");
    let mark = h.mark();
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(w, id, "Nobody", None)
    });
    assert!(
        h.text_since(mark)
            .contains("No description found for that user.")
    );
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

#[test]
fn viewing_and_approving_a_record_updates_the_store_and_the_cache() {
    let mut h = Harness::sysop(|_| {});
    let target = AccountId(2);
    let record = silvermere_types::records::Description {
        text: "Waiting words.".into(),
        approved: false,
        updated: 1,
    };
    h.engine.world.session_mut(h.id).unwrap().description = Some(record.clone());
    h.line("*");
    h.line("S");
    h.line("V");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(
            w,
            id,
            "Tester",
            Some((target, record.clone())),
        )
    });
    let out = h.text_since(mark);
    assert!(out.contains("Waiting words."));
    assert!(out.contains("not been validated"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));

    h.line("A");
    let mark = h.mark();
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(
            w,
            id,
            "Tester",
            Some((
                target,
                silvermere_types::records::Description {
                    text: "Waiting words.".into(),
                    approved: false,
                    updated: 1,
                },
            )),
        )
    });
    assert!(h.text_since(mark).contains("Done."));
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::Persist(PersistRequest::Description { account, record })
            if *account == target && record.approved
    )));
}

// The listing is one burst: the hint, every user-id and the count
// (tests/captures/plus-v10/plus-describe-approval, one row; the registry recording with three
// shows the same for a longer one).
#[test]
fn the_listing_prints_the_names_and_the_count_at_once() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    let pressed = h.mark();
    h.line("L");
    // the hint belongs to the answer, not to the request
    assert!(
        !h.text_since(pressed)
            .contains("Press <enter> to stop the listing.")
    );
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_listing(
            w,
            id,
            vec!["Lars".into(), "Mia".into()],
        )
    });
    let out = h.text_since(pressed);
    assert!(
        out.contains("Press <enter> to stop the listing."),
        "{out:?}"
    );
    assert!(out.contains("Lars"), "{out:?}");
    assert!(out.contains("Mia"), "{out:?}");
    assert!(out.contains("2 descriptions found."), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// Enter before the answer arrives must not end a listing that has not started: the answer
// still lists.
#[test]
fn an_early_enter_does_not_swallow_the_listing() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    h.line("L");
    let mark = h.mark();
    h.line("");
    assert!(h.text_since(mark).is_empty());
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopList)));

    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_listing(w, id, vec!["Lars".into()])
    });
    let out = h.text_since(mark);
    assert!(out.contains("Lars"), "{out:?}");
    assert!(out.contains("1 descriptions found."), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// An answer that comes back after the session has left the listing step is dropped, not shown
// over the next screen.
#[test]
fn a_listing_answer_after_leaving_the_step_is_ignored() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    h.line("L");
    let id = h.id;
    h.custom(move |w| silvermere_engine::session::on_login(w, id));
    assert_eq!(h.state(), Some(SessionState::Start));

    let mark = h.mark();
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_listing(w, id, vec!["Lars".into()])
    });
    assert!(h.text_since(mark).is_empty());
    assert_eq!(h.state(), Some(SessionState::Start));
}

// The add-on's charge rules: `plus-registry-charge` records the prompt and the empty save,
// and `plus-describe-approval-charge` records the free unapproved re-edit and the save-time
// deduction. See docs/engine/majormud-plus.md, "Descriptions".
#[test]
fn a_charge_is_taken_before_an_empty_save_and_not_for_an_unapproved_edit() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = false;
        w.config.plus.desc_copper = 100;
        w.config.plus.desclen = 2;
    });
    h.line("*");
    h.line("D");
    h.line("D");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionConfirm))
    );
    h.line("Y");
    h.line(".");
    assert!(h.description().is_none());
    assert_eq!(h.copper(), 49_900);
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::Persist(PersistRequest::DeleteDescription { .. })
    )));

    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = true;
        w.config.plus.desc_copper = 100;
        w.config.plus.desclen = 2;
    });
    h.set_description("Old pending words.", false);
    let before = h.copper();
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("New pending words.");
    h.line(".");
    assert_eq!(h.copper(), before);
    assert_eq!(h.description().unwrap().text, "New pending words.");
}

#[test]
fn a_failed_payment_redraws_the_attempted_text_with_the_warning() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = false;
        w.config.plus.desc_copper = 100;
        w.config.plus.desclen = 2;
    });
    if let Some(c) = h.engine.world.session_mut(h.id).unwrap().character.as_mut() {
        c.coins.copper = 0;
    }
    h.set_description("Old approved words.", true);
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("Y");
    h.line("Attempted words.");
    h.line(".");
    let out = h.text_since(0);
    assert!(out.contains("You do not have enough copper"));
    assert!(out.contains("Attempted words."));
    assert!(out.contains("not been approved yet"));
    assert_eq!(h.description().unwrap().text, "Old approved words.");
    assert!(
        !h.log
            .iter()
            .any(|o| matches!(o, EngineOutput::Persist(PersistRequest::Description { .. })))
    );
}

fn record(text: &str, approved: bool) -> silvermere_types::records::Description {
    silvermere_types::records::Description {
        text: text.into(),
        approved,
        updated: 1,
    }
}

// `S` is the add-on's sysop menu and is offered only to a sysop: the plus-menu capture (a
// player) has no `[S]` line, and the sysop-plus-tools capture opens it from a sysop's.
#[test]
fn the_sysop_menu_opens_only_for_a_sysop() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("S");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));

    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// `A` is the add-on's unadvertised placeholder: a non-sysop gets the Plus menu again (the
// tests/captures/plus-v10/plus-menu capture), and a sysop gets a plain `Not implemented yet.`
// with no repaint and no prompt (tests/captures/plus-v10/plus-plusmenu-a-sysop).
#[test]
fn a_non_sysop_repaints_and_a_sysop_sees_not_implemented() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    let mark = h.mark();
    h.line("A");
    let out = h.text_since(mark);
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    assert!(out.contains("MUDENT"));
    assert!(!out.contains("Not implemented yet."));
    assert!(!out.contains("Invalid Entry!"));

    let mut h = Harness::sysop(|_| {});
    h.line("*");
    let mark = h.mark();
    h.line("A");
    let out = h.text_since(mark);
    assert!(out.contains("Not implemented yet."));
    assert!(
        !out.contains("MUDENT"),
        "the captured placeholder has no prompt after it: {out:?}"
    );
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
}

// `V` prints the stored text and shows the unapproved warning only when the bit is clear.
// The sysop-plus-tools capture has `V` with and without a record; it had no unapproved text
// to show (`NEEDAPPR NO`), so the warning itself is pinned from the add-on's screen.
#[test]
fn viewing_an_approved_description_prints_it_without_the_warning() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    h.line("V");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(
            w,
            id,
            "Tester",
            Some((AccountId(1), record("Approved words.", true))),
        )
    });
    let out = h.text_since(mark);
    assert!(out.contains("Approved words."));
    assert!(!out.contains("not been validated"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// The add-on's `No description found.` answer is also the failed-read answer, and the
// sysop prompt returns; the sysop-plus-tools capture has the no-record answer.
#[test]
fn a_missing_or_failed_view_answers_and_restores_the_prompt() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    h.line("V");
    let mark = h.mark();
    let id = h.id;
    // a store that cannot read answers no record, so the sysop is never left waiting
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(w, id, "Nobody", None)
    });
    let out = h.text_since(mark);
    assert!(out.contains("No description found."));
    assert!(out.contains("MUDENT"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// `D` prints `Deleting the description for <user>:` with the text, deletes the row and
// clears an online cache. The sysop-plus-tools capture records `V` and `A`, not `D`, so its
// wording is pinned from the add-on's sysop screen.
#[test]
fn deleting_a_record_names_it_prints_it_and_clears_the_target() {
    let mut h = Harness::sysop(|_| {});
    let target = h.online_target(AccountId(2), "Target");
    h.engine.world.session_mut(target).unwrap().description = Some(record("Gone words.", true));
    h.line("*");
    h.line("S");
    h.line("D");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(
            w,
            id,
            "Target",
            Some((AccountId(2), record("Gone words.", true))),
        )
    });
    let out = h.text_since(mark);
    assert!(out.contains("Deleting the description for Target:"));
    assert!(out.contains("Gone words."));
    assert!(
        h.engine
            .world
            .session(target)
            .unwrap()
            .description
            .is_none()
    );
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::Persist(PersistRequest::DeleteDescription { account })
            if *account == AccountId(2)
    )));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// Approving an online player updates that session's cache immediately, so a viewer sees the
// approval without waiting for the next login read.
#[test]
fn approving_updates_an_online_targets_cache() {
    let mut h = Harness::sysop(|_| {});
    let target = h.online_target(AccountId(2), "Target");
    h.engine.world.session_mut(target).unwrap().description = Some(record("Waiting words.", false));
    h.line("*");
    h.line("S");
    h.line("A");
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_lookup(
            w,
            id,
            "Target",
            Some((AccountId(2), record("Waiting words.", false))),
        )
    });
    let cached = h
        .engine
        .world
        .session(target)
        .unwrap()
        .description
        .clone()
        .expect("the target keeps its text");
    assert_eq!(cached.text, "Waiting words.");
    assert!(cached.approved);
}

// An empty `A` answer re-prompts without repeating the verb, as the add-on's approve prompt
// does in the sysop-plus-tools capture.
#[test]
fn an_empty_approval_line_re_prompts_without_the_verb() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    h.line("A");
    let mark = h.mark();
    h.line("");
    let out = h.text_since(mark);
    assert!(out.contains(" which user's description? "));
    assert!(!out.contains("Approve which user's description?"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopApprove)));
}

// `V` and `D` reprint their full prompt on an empty answer; only `A` drops its verb, the
// add-on's own inconsistency.
#[test]
fn an_empty_view_or_delete_line_repeats_its_prompt() {
    for (key, prompt, step) in [
        ("V", "View which user's description? ", PlusStep::SysopView),
        (
            "D",
            "Delete which user's description? ",
            PlusStep::SysopDelete,
        ),
    ] {
        let mut h = Harness::sysop(|_| {});
        h.line("*");
        h.line("S");
        h.line(key);
        let mark = h.mark();
        h.line("");
        let out = h.text_since(mark);
        assert!(out.contains(prompt), "{key}: {out:?}");
        assert_eq!(
            out.matches("which user's description? ").count(),
            1,
            "{key}: {out:?}"
        );
        assert_eq!(h.state(), Some(SessionState::Plus(step)));
    }
}

// `L` with no unapproved rows prints the stop hint and `No descriptions found!`, then
// restores the sysop prompt (the tests/captures/plus-v10/sysop-plus-tools capture).
#[test]
fn an_empty_listing_reports_none_and_returns_to_the_menu() {
    let mut h = Harness::sysop(|_| {});
    h.line("*");
    h.line("S");
    let mark = h.mark();
    h.line("L");
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::sysop::on_description_listing(w, id, Vec::new())
    });
    let out = h.text_since(mark);
    let hint = out.find("Press <enter> to stop the listing.");
    let none = out.find("No descriptions found!");
    assert!(hint.is_some(), "{out:?}");
    assert!(none.is_some(), "{out:?}");
    assert!(hint < none, "{out:?}");
    assert!(out.contains("MUDENT"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::SysopMenu)));
}

// The add-on's charge rule, from `plus-registry-charge` and `plus-describe-approval-charge`:
// an unapproved text that was already paid for is free to re-edit only while approval is
// required; with approval off the save charges.
#[test]
fn an_unapproved_text_is_free_only_while_approval_is_required() {
    // with approval off, the free re-edit no longer applies and the save charges, so the
    // confirmation is shown first
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = false;
        w.config.plus.desc_copper = 100;
        w.config.plus.desclen = 2;
    });
    h.set_description("Old pending words.", false);
    let before = h.copper();
    h.line("*");
    h.line("D");
    h.line("D");
    assert!(h.text().contains("This will cost you"));
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionConfirm))
    );
    h.line("Y");
    h.line("New words.");
    h.line(".");
    assert_eq!(h.copper(), before - 100);
    assert_eq!(h.description().unwrap().text, "New words.");
    assert!(h.description().unwrap().approved);
}

// A free edit stays free if the sysop approves the pending row while the editor is open; the
// charge was fixed when the editor opened, so the save does not turn it into a silent debit.
#[test]
fn approving_during_an_edit_does_not_charge_it() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = true;
        w.config.plus.desc_copper = 100;
        w.config.plus.desclen = 2;
    });
    h.set_description("Old pending words.", false);
    let before = h.copper();
    h.line("*");
    h.line("D");
    h.line("D");
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::DescriptionEditor))
    );
    h.set_description("Old pending words.", true);
    h.line("New words.");
    h.line(".");
    assert_eq!(h.copper(), before);
    assert_eq!(h.description().unwrap().text, "New words.");
}

// An empty save still charges, except for an unapproved text that was already paid for.
#[test]
fn an_empty_save_is_free_when_the_pending_text_was_already_paid_for() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = true;
        w.config.plus.desc_copper = 100;
        w.config.plus.desclen = 2;
    });
    h.set_description("Old pending words.", false);
    let before = h.copper();
    h.line("*");
    h.line("D");
    h.line("D");
    h.line("");
    h.line(".");
    assert_eq!(h.copper(), before);
    assert!(h.description().is_none());
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::Persist(PersistRequest::DeleteDescription { .. })
    )));
}

// Aborting an edit reloads the stored text and its bit, so an approved text prints no
// warning (the plus-describe capture's Ctrl-O abort and confirmation).
#[test]
fn abandoning_an_approved_edit_does_not_warn() {
    let mut h = Harness::new(|w| {
        w.config.plus.need_approval = true;
        w.config.plus.desclen = 2;
    });
    h.set_description("Old approved words.", true);
    h.line("*");
    h.line("D");
    h.line("D");
    let mark = h.mark();
    h.key(0x0F);
    let out = h.text_since(mark);
    assert!(out.contains("Old approved words."));
    assert!(!out.contains("not been approved yet"));
    assert_eq!(h.description().unwrap().text, "Old approved words.");
    assert!(h.description().unwrap().approved);
}

#[test]
fn the_registry_editor_saves_and_discards() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
    assert!(h.text().contains("MUDREG"));
    let mark = h.mark();
    h.line("");
    assert!(h.text_since(mark).contains("MUDREG"));

    h.line("E");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));
    let out = h.text_since(mark);
    assert!(out.contains("Current registry settings:"));
    assert!(out.contains("Default based on time played"));
    assert!(out.contains("Birthplace: "));
    // the stock editor numbers its fields right-aligned: ` 1->` to ` 9->`, then `10->` and
    // `11->` (the tests/captures/plus-v10/plus-registry capture)
    assert!(out.contains("\x1b[0;37m 1->"));
    assert!(out.contains("\x1b[0;37m 9->"));
    assert!(out.contains("\x1b[0;37m10->"));
    assert!(out.contains("\x1b[0;37m11->"));

    h.line("1");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryField)));
    assert!(h.text().contains("Your character's birthplace: "));
    h.line("The Hollow");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));
    assert!(h.text().contains("The Hollow"));

    h.line("11");
    assert!(h.text().contains("Setting an age of"));
    h.line("42");
    h.line("X");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
    let (firstname, saved) = h.saved_registry().expect("the store got the registry");
    assert_eq!(firstname, "Tester");
    assert_eq!((saved.age, saved.lines[0].as_str()), (42, "The Hollow"));
    assert_eq!(h.registry().unwrap().age, 42);

    h.line("E");
    h.line("1");
    h.line("Elsewhere");
    h.line("Q");
    assert_eq!(h.registry().unwrap().lines[0], "The Hollow");
    assert_eq!(
        h.log
            .iter()
            .filter(|o| matches!(o, EngineOutput::Persist(PersistRequest::Registry { .. })))
            .count(),
        1
    );
}

#[test]
fn the_registry_editor_starts_from_the_loaded_registry() {
    let mut h = Harness::new(|_| {});
    h.engine.world.session_mut(h.id).unwrap().registry = Some(Registry {
        age: 30,
        lines: [
            "The Hollow".into(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        updated: 0,
    });
    h.line("*");
    h.line("R");
    h.line("E");
    let out = h.text_since(0);
    assert!(out.contains("The Hollow"));
    assert!(out.contains("\x1b[0;36;40m30"));
}

// A character created after a reroll has no cache until its first name's row is read: `E`
// asks for the row instead of editing an empty draft over it (`RegistryLoad`), and the
// answer opens the editor on the stored lines.
#[test]
fn a_new_character_reads_the_registry_its_name_already_has() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
    }
    h.line("*");
    h.line("R");
    let mark = h.mark();
    h.line("E");
    assert!(
        h.log[mark..].iter().any(|o| matches!(
            o,
            EngineOutput::RegistryLoad { name, .. } if name == "Tester"
        )),
        "{:?}",
        &h.log[mark..]
    );
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
    assert!(!h.text_since(mark).contains("Current registry settings:"));

    let id = h.id;
    let seq = h.load_seq();
    let mut registry = Registry::default();
    registry.lines[0] = "The Hollow".into();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load(w, id, "Tester", Some(registry), seq)
    });
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));
    assert!(h.text_since(mark).contains("The Hollow"));
    assert_eq!(
        h.engine
            .world
            .session(h.id)
            .unwrap()
            .registry
            .as_ref()
            .unwrap()
            .lines[0],
        "The Hollow"
    );
}

// A name validated with the add-on off reads no registry: the session stays unloaded rather
// than treating `None` as an empty row, and a session that needs the row reads it on demand.
#[test]
fn a_validated_name_without_the_add_on_reads_no_registry() {
    let mut h = Harness::new(|w| w.config.addons = vec!["none".into()]);
    let id = h.id;
    {
        let s = h.engine.world.session_mut(id).unwrap();
        s.state = SessionState::NewChar(NewCharStep::Validating);
        s.character
            .as_mut()
            .unwrap()
            .settings
            .remove(silvermere_types::flags::PlayerSettings::VALIDATED);
        s.registry = None;
        s.registry_loaded = false;
    }
    let mark = h.mark();
    h.custom(move |w| silvermere_engine::state::newchar::validate_name::on_checked(w, id, false));
    assert!(
        !h.log[mark..]
            .iter()
            .any(|o| matches!(o, EngineOutput::RegistryLoad { .. })),
        "{:?}",
        &h.log[mark..]
    );
    let s = h.engine.world.session(id).unwrap();
    assert!(s.registry.is_none());
    assert!(!s.registry_loaded);
}

// An online character whose cache has not been read yet does not shadow the store answer:
// a lookup after a reroll shows the row the first name already has.
#[test]
fn a_lookup_uses_the_store_until_the_cache_is_loaded() {
    let mut h = Harness::new(|_| {});
    let character = h
        .engine
        .world
        .session(h.id)
        .unwrap()
        .character
        .clone()
        .unwrap();
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
    }
    h.line("*");
    h.line("R");
    h.line("L");
    let mark = h.mark();
    let id = h.id;
    let mut registry = Registry::default();
    registry.lines[0] = "The Hollow".into();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_lookup(
            w,
            id,
            "Tester",
            Some((character, Some(registry))),
            false,
        )
    });
    assert!(h.text_since(mark).contains("The Hollow"));
}

// The registry is keyed by first name, so deleting the character clears the cache: the
// next character on the channel must not inherit it.
#[test]
fn deleting_the_character_clears_the_registry_cache() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = Some(Registry::default());
        s.registry_loaded = true;
        s.registry_draft = Some(Registry::default());
        s.registry_field = Some(1);
    }
    silvermere_engine::player::delete_player(&mut h.engine.world, h.id);
    let s = h.engine.world.session(h.id).unwrap();
    assert!(s.registry.is_none());
    assert!(!s.registry_loaded);
    assert!(s.registry_draft.is_none());
    assert!(s.registry_field.is_none());
}

// An answer for a name the session no longer holds (a reroll or a rename while the read
// was in flight) is ignored.
#[test]
fn a_late_registry_load_for_the_old_name_is_ignored() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.character.as_mut().unwrap().firstname = "Newname".into();
        s.registry = None;
        s.registry_loaded = false;
    }
    let id = h.id;
    let seq = h.load_seq();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load(
            w,
            id,
            "Tester",
            Some(Registry::default()),
            seq,
        )
    });
    let s = h.engine.world.session(id).unwrap();
    assert!(s.registry.is_none());
    assert!(!s.registry_loaded);
}

// A failed registry read must not open the editor on an empty draft: the waiting `E` is
// answered, the cache stays unloaded, and a later `E` reads again.
#[test]
fn a_failed_registry_load_answers_without_opening_the_editor() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
    }
    h.line("*");
    h.line("R");
    let mark = h.mark();
    h.line("E");
    let id = h.id;
    let seq = h.load_seq();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load_failed(w, id, "Tester", seq)
    });
    let out = h.text_since(mark);
    assert!(out.contains("could not be read"), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
    let s = h.engine.world.session(id).unwrap();
    assert!(s.registry.is_none());
    assert!(!s.registry_loaded);
    assert!(!s.registry_edit_pending);
    assert!(s.registry_draft.is_none());
}

// A failed load that the player is no longer waiting for is ignored: they left the registry
// menu after `E`, and the answer must not drag them back.
#[test]
fn a_failed_registry_load_after_leaving_the_menu_is_ignored() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
    }
    h.line("*");
    h.line("R");
    h.line("E"); // asks for the row
    h.line("X"); // back to the Plus menu before the answer
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    let mark = h.mark();
    let id = h.id;
    let seq = h.load_seq();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load_failed(w, id, "Tester", seq)
    });
    assert_eq!(h.text_since(mark), "");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    let s = h.engine.world.session(id).unwrap();
    assert!(s.registry.is_none());
    assert!(!s.registry_loaded);
    assert!(!s.registry_edit_pending);
}

// The load sent when a name is validated has nobody waiting: a failed one stays silent and
// leaves the cache unloaded rather than turning it into an empty row.
#[test]
fn a_failed_background_registry_load_leaves_the_cache_unloaded() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
        s.registry_edit_pending = false;
    }
    let mark = h.mark();
    let id = h.id;
    let seq = h.load_seq();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load_failed(w, id, "Tester", seq)
    });
    assert_eq!(h.text_since(mark), "");
    let s = h.engine.world.session(id).unwrap();
    assert!(s.registry.is_none());
    assert!(!s.registry_loaded);
}

// A name validated with the add-on on asks the store for that name's registry: a registry is
// keyed by first name, so a reroll or a reused name starts from the row the name already has,
// not an empty draft (tests/captures/plus-v10/plus-registry-inherit).
#[test]
fn a_validated_name_loads_the_registry_its_name_already_has() {
    let mut h = Harness::new(|w| w.config.addons = vec!["plus".into()]);
    let id = h.id;
    {
        let s = h.engine.world.session_mut(id).unwrap();
        s.state = SessionState::NewChar(NewCharStep::Validating);
        s.character
            .as_mut()
            .unwrap()
            .settings
            .remove(silvermere_types::flags::PlayerSettings::VALIDATED);
        s.registry = None;
        s.registry_loaded = false;
    }
    let mark = h.mark();
    h.custom(move |w| silvermere_engine::state::newchar::validate_name::on_checked(w, id, false));
    assert!(
        h.log[mark..].iter().any(|o| matches!(
            o,
            EngineOutput::RegistryLoad { name, .. } if name == "Tester"
        )),
        "{:?}",
        &h.log[mark..]
    );
}

// A load a newer `E` has overtaken is ignored, so the editor opens on the latest answer
// rather than the first one to come back.
#[test]
fn a_superseded_registry_load_does_not_open_the_editor() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
    }
    h.line("*");
    h.line("R");
    h.line("E");
    let first = h.load_seq();
    h.line("E");
    let second = h.load_seq();
    assert_ne!(first, second);

    let id = h.id;
    let mut stale = Registry::default();
    stale.lines[0] = "Stale".into();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load(w, id, "Tester", Some(stale), first)
    });
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
    assert!(h.engine.world.session(id).unwrap().registry.is_none());

    let mut latest = Registry::default();
    latest.lines[0] = "Latest".into();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load(w, id, "Tester", Some(latest), second)
    });
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));
    assert_eq!(
        h.engine
            .world
            .session(id)
            .unwrap()
            .registry
            .as_ref()
            .unwrap()
            .lines[0],
        "Latest"
    );
}

// A load that was under way when the player saved must not put the pre-save row back over
// the cache: a later `E` would then edit and save the old lines again.
#[test]
fn a_registry_load_after_a_save_does_not_overwrite_it() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.registry = None;
        s.registry_loaded = false;
    }
    h.line("*");
    h.line("R");
    h.line("E");
    let seq = h.load_seq();
    let id = h.id;
    let mut before = Registry::default();
    before.lines[0] = "Before".into();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load(w, id, "Tester", Some(before), seq)
    });
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));

    h.line("1");
    h.line("Saved");
    h.line("X");
    assert_eq!(
        h.engine
            .world
            .session(id)
            .unwrap()
            .registry
            .as_ref()
            .unwrap()
            .lines[0],
        "Saved"
    );

    let mut stale = Registry::default();
    stale.lines[0] = "Before".into();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_load(w, id, "Tester", Some(stale), seq)
    });
    assert_eq!(
        h.engine
            .world
            .session(id)
            .unwrap()
            .registry
            .as_ref()
            .unwrap()
            .lines[0],
        "Saved"
    );
}

// A registry is keyed by the character's first name, so `E` with no character has nothing
// to read or edit: answer the key with the prompt instead of leaving the menu silent.
#[test]
fn a_registry_edit_without_a_character_answers_with_the_prompt() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.character = None;
        s.registry = None;
        s.registry_loaded = false;
        s.state = SessionState::MainMenu;
    }
    h.line("*");
    h.line("R");
    let mark = h.mark();
    h.line("E");
    let out = h.text_since(mark);
    assert!(out.contains("MUDREG"), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
    assert!(
        !h.log[mark..]
            .iter()
            .any(|o| matches!(o, EngineOutput::RegistryLoad { .. }))
    );
}

// The registry line is a 60-character field, cut on entry, and a lone `.` clears it: 70
// characters sent, 60 echoed and stored, then an empty line
// (tests/captures/plus-v10/plus-registry-field-limits).
#[test]
fn a_registry_field_is_cut_to_sixty_and_a_dot_clears_it() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    h.line("E");
    h.line("1");
    h.line(&"x".repeat(70));
    h.line("X");
    assert_eq!(h.saved_registry().unwrap().1.lines[0].chars().count(), 60);

    h.line("E");
    h.line("1");
    h.line(".");
    h.line("X");
    assert_eq!(h.registry().unwrap().lines[0], "");
}

// An invalid field number is refused nowhere: the board echoes the choice, then an empty
// line redraws the settings and the choice with no message at all
// (tests/captures/plus-v10/plus-registry-invalid-entry, for `99`, `12` and `Z`).
#[test]
fn an_invalid_registry_field_redraws_without_a_refusal() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    h.line("E");
    let mark = h.mark();
    h.line("99");
    let out = h.text_since(mark);
    assert!(!out.contains("Invalid Entry!"), "{out:?}");
    assert!(out.contains("Birthplace: "), "{out:?}");
    assert!(out.contains("Choice:"), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));
    let mark = h.mark();
    h.line("");
    let out = h.text_since(mark);
    assert!(!out.contains("Invalid Entry!"), "{out:?}");
    assert!(out.contains("Choice:"), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryEdit)));
}

fn escape(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|&b| std::ascii::escape_default(b))
        .map(char::from)
        .collect()
}

// The registry card as the plus-registry capture shows it: committed layout, with the five
// fixed fields padded or cut to 15 columns by the caller. A line left empty is not printed
// at all, and a fresh character's zero age prints the start age
// (tests/captures/plus-v10/plus-registry-partial-card).
#[test]
fn the_registry_card_shows_the_character_and_the_stored_fields() {
    let mut h = Harness::new(|w| {
        w.races.get_mut(&RaceNo(1)).unwrap().name = "Human".into();
    });
    let mut character = h
        .engine
        .world
        .session(h.id)
        .unwrap()
        .character
        .clone()
        .unwrap();
    character.firstname = "Nester".into();
    character.lastname = "TheDupe".into();
    character.title = "the Bold".into();
    character.sex = b'M';
    character.haircol = 4;
    character.hairlen = 1;
    character.eyecol = 13;
    character.evil = 0;
    character.gang.clear();
    character.lifemins = 0;
    h.line("*");
    h.line("R");
    h.line("L");
    let mark = h.mark();
    let id = h.id;
    let mut registry = Registry::default();
    registry.lines[0] = "The Hollow".into();
    let offline = character.clone();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_lookup(
            w,
            id,
            "Nester",
            Some((offline, Some(registry))),
            false,
        )
    });
    let out = h.text_since(mark);
    insta::assert_snapshot!("registry_card", common::redact(&escape(out.as_bytes())));
    assert!(out.contains("Human          "));
    assert!(out.contains("Male           "));
    assert!(out.contains("brown          "));
    assert!(out.contains("short          "));
    assert!(out.contains("hazel          "));
    assert!(out.contains("Neutral"));
    assert!(out.contains("None"));
    assert!(out.contains("Age: \x1b[36m17"));
    assert!(out.contains("Birthplace: "));
    assert!(out.contains("The Hollow"));
    assert!(out.contains("Lookup which user? "));
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::RegistryLookup))
    );

    let mark = h.mark();
    let id = h.id;
    let registry = Registry {
        age: 42,
        ..Registry::default()
    };
    let offline = character.clone();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_lookup(
            w,
            id,
            "Nester",
            Some((offline, Some(registry))),
            false,
        )
    });
    assert!(h.text_since(mark).contains("Age: \x1b[36m42"));
}

// A lookup keys the character first name, so an account user-id answers `User not found!`
// (tests/captures/plus-v10/plus-registry-key: `L kore` then `L Aldric`).
#[test]
fn a_missing_registry_lookup_answers_and_re_prompts() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    h.line("L");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_lookup(w, id, "Nobody", None, false)
    });
    let out = h.text_since(mark);
    assert!(out.contains("User not found!"));
    assert!(out.contains("Lookup which user? "));
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::RegistryLookup))
    );
    h.line("x");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
}

// The listing arrives in one burst: the hint, every name and the count
// (tests/captures/plus-v10/plus-registry-stop-early, three entries), and the line after it is
// the menu's, not a stop.
#[test]
fn the_registry_search_prints_the_names_and_the_count_at_once() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    h.line("S");
    h.line("");
    assert!(
        h.log
            .iter()
            .any(|o| matches!(o, EngineOutput::RegistryListing { from: 'A', .. }))
    );
    let id = h.id;
    let mark = h.mark();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_listing(
            w,
            id,
            vec!["Lars".into(), "Mia".into()],
        )
    });
    let out = h.text_since(mark);
    assert!(
        out.contains("Press <enter> to stop the listing."),
        "{out:?}"
    );
    assert!(out.contains("Lars"), "{out:?}");
    assert!(out.contains("Mia"), "{out:?}");
    assert!(out.contains("2 registry entries found."), "{out:?}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));

    let mark = h.mark();
    h.line("");
    assert!(h.text_since(mark).contains("MUDREG"), "the menu repaints");

    h.line("S");
    h.line("m");
    assert!(
        h.log
            .iter()
            .any(|o| matches!(o, EngineOutput::RegistryListing { from: 'M', .. }))
    );
}

// The add-on's empty-search answer, as the plus-registry-search-empty capture shows it: the
// no-record answer goes out and the next line, the stock listing's stop line, answers it
// again.
#[test]
fn an_empty_registry_search_answers_twice() {
    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    h.line("S");
    h.line("z");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| silvermere_engine::state::plus::registry::on_listing(w, id, Vec::new()));
    let out = h.text_since(mark);
    assert!(out.contains("No registry entries found!"));
    assert!(out.contains("MUDREG"));
    assert_eq!(
        h.state(),
        Some(SessionState::Plus(PlusStep::RegistryListing))
    );

    let mark = h.mark();
    h.line("");
    assert!(h.text_since(mark).contains("No registry entries found!"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
}

#[test]
// The sysop's `R` asks, removes, and answers with the same line whether or not a row existed;
// the character itself survives, so a later `L` prints the card without the removed lines
// (tests/captures/plus-v10/plus-registry-sysop-remove).
fn a_sysop_removes_a_registry_and_clears_an_online_cache() {
    let mut h = Harness::sysop(|_| {});
    let target = h.online_target(AccountId(2), "Target");
    h.engine.world.session_mut(target).unwrap().registry = Some(Registry::default());
    h.line("*");
    h.line("R");
    assert!(h.text().contains("Remove a Registry entry"));
    h.line("R");
    assert!(h.text().contains("Remove which user? "));
    let mark = h.mark();
    h.line("Target");
    let out = h.text_since(mark);
    assert!(out.contains("Removed custom registry for Target"));
    assert!(h.log.iter().any(|o| matches!(
        o,
        EngineOutput::Persist(PersistRequest::DeleteRegistry { firstname })
            if firstname == "Target"
    )));
    assert!(h.engine.world.session(target).unwrap().registry.is_none());
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));

    // a name with no row gets the same answer, and the lookup still finds the character
    let mark = h.mark();
    h.line("R");
    h.line("Nobody");
    assert!(
        h.text_since(mark)
            .contains("Removed custom registry for Nobody")
    );
    let character = h
        .engine
        .world
        .session(target)
        .unwrap()
        .character
        .clone()
        .unwrap();
    h.line("L");
    let mark = h.mark();
    let id = h.id;
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_lookup(
            w,
            id,
            "Target",
            Some((character, None)),
            false,
        )
    });
    let card = h.text_since(mark);
    assert!(card.contains("Name: "), "{card:?}");
    assert!(!card.contains("Birthplace: "), "{card:?}");
    h.line("x");

    let mut h = Harness::new(|_| {});
    h.line("*");
    h.line("R");
    h.line("R");
    assert!(h.text().contains("Invalid Entry!"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::RegistryMenu)));
}

// Stock has only the BBS-global `/mudreg`; in-realm `MUDREG` is parsed as speech
// (tests/captures/plus-v10/plus-mudreg-speech). The port adds the in-realm command as a
// designed difference (docs/differences.md, "MajorMUD Plus").
#[test]
fn the_mudreg_command_asks_for_the_card_only_with_the_add_on() {
    let mut h = Harness::new(|w| {
        w.races.get_mut(&RaceNo(1)).unwrap().name = "Human".into();
    });
    h.engine.world.session_mut(h.id).unwrap().state = SessionState::Playing;
    let mark = h.mark();
    h.line("MUDREG Tester");
    assert!(
        h.log[mark..].iter().any(|o| matches!(
            o,
            EngineOutput::RegistryLookup { name, command: true, .. } if name == "Tester"
        )),
        "{:?}",
        &h.log[mark..]
    );
    let id = h.id;
    let character = h
        .engine
        .world
        .session(id)
        .unwrap()
        .character
        .clone()
        .unwrap();
    h.custom(move |w| {
        silvermere_engine::state::plus::registry::on_lookup(
            w,
            id,
            "Tester",
            Some((character, None)),
            true,
        )
    });
    let out = h.text_since(mark);
    assert!(out.contains("Tester"));
    assert!(out.contains("Name: "));
    assert!(out.ends_with('>'), "{out:?}");

    let mut h = Harness::new(|w| w.config.addons = vec!["none".into()]);
    h.engine.world.session_mut(h.id).unwrap().state = SessionState::Playing;
    let mark = h.mark();
    h.line("MUDREG Tester");
    assert!(
        !h.log[mark..]
            .iter()
            .any(|o| matches!(o, EngineOutput::RegistryLookup { .. }))
    );
}

// The card is a read, but a delayed player's line is swallowed as every command's is
// (`dispatch`'s delay safeguard): no request goes out and no card comes back.
#[test]
fn a_delayed_player_cannot_ask_for_the_card() {
    let mut h = Harness::new(|_| {});
    {
        let s = h.engine.world.session_mut(h.id).unwrap();
        s.state = SessionState::Playing;
        s.character.as_mut().unwrap().delay = 3;
    }
    let mark = h.mark();
    h.line("MUDREG Tester");
    assert!(
        !h.log[mark..]
            .iter()
            .any(|o| matches!(o, EngineOutput::RegistryLookup { .. })),
        "{:?}",
        &h.log[mark..]
    );
    assert!(!h.text_since(mark).contains("Name: "));
}

// The add-on's menu layout and short lines, as docs/engine/majormud-plus.md ("State and
// entry", "Descriptions", "Sysop description tools", "Registries", "Buying a life") records
// them from its shipped message file and option records. The tests/captures/plus-v10/ set
// confirms the menu markers, prompt, labels, life cap and quirks. The long screens come from
// the stock package's `WCCMMPLS.MSG` and are redacted, so the pins hold the layout and the
// short lines without committing the add-on's prose; `bin/silvermere/tests/plus_screens.rs`
// checks the screens' words over a socket.
#[test]
fn the_plus_screens_are_pinned() {
    let mut h = Harness::sysop(|w| {
        w.config.plus.desc_copper = 250;
        w.config.plus.desclen = 2;
        w.config.plus.buy_life = true;
    });
    let mut out = String::new();
    let mut add = |name: &str, h: &Harness, mark: usize| {
        out.push_str(&format!(
            "{name}:\n{}|\n",
            // redacted before escaping, so an apostrophe in the add-on's prose still matches
            escape(common::redact(&String::from_utf8_lossy(&h.bytes_since(mark))).as_bytes())
        ));
    };

    let mark = h.mark();
    h.line("*");
    add("main_menu", &h, mark);

    let mark = h.mark();
    h.line("D");
    add("description_menu", &h, mark);

    let mark = h.mark();
    h.line("D");
    add("description_cost", &h, mark);

    h.line("N");
    let mark = h.mark();
    h.line("A");
    add("description_about", &h, mark);

    h.line("X");
    let mark = h.mark();
    h.line("I");
    add("information", &h, mark);

    let mark = h.mark();
    h.line("S");
    add("sysop_menu", &h, mark);

    h.line("X");
    let mark = h.mark();
    h.line("R");
    add("registry_menu", &h, mark);

    let mark = h.mark();
    h.line("E");
    add("registry_editor", &h, mark);

    h.line("Q");
    h.line("X");
    let mark = h.mark();
    h.line("L");
    add("life_confirm", &h, mark);

    insta::assert_snapshot!("screens", out);
}

// The life purchase: the price screen first, then the checks on a yes, and `Y` buys. The
// plus-life capture has the cap refusal and the `N` decline; plus-life-purchase has the
// success line (`You have purchased an additional life for your character.`) and the `y`/`ye`
// answers; plus-life-purchase-poor has the copper refusal.
#[test]
fn buying_a_life_charges_copper_and_adds_one() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(3);
    if let Some(c) = h.engine.world.session_mut(h.id).unwrap().character.as_mut() {
        c.settings
            .insert(silvermere_types::flags::PlayerSettings::VALIDATED);
    }
    h.line("*");
    let mark = h.mark();
    h.line("L");
    let out = h.text_since(mark);
    assert!(out.contains("This will cost you"));
    assert!(out.contains("10000"));
    assert!(out.contains("Are you sure that you wish to continue?"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::LifeConfirm)));

    let saves = h.saved_characters();
    let mark = h.mark();
    h.line("Y");
    assert!(
        h.text_since(mark)
            .contains("You have purchased an additional life for your character.")
    );
    assert_eq!(h.lives(), 4);
    assert_eq!(h.copper(), 40_000);
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    assert!(h.saved_characters() > saves);
}

// The price is fixed at the prompt, so a config change between the question and the answer
// cannot charge a different amount from the one the player confirmed.
#[test]
fn the_life_price_is_fixed_when_it_is_shown() {
    let mut h = Harness::new(|w| {
        w.config.plus.buy_life = true;
        w.config.plus.life_copper = 100;
    });
    h.line("*");
    h.line("L");
    assert!(h.text().contains("100"));
    h.engine.world.config.plus.life_copper = 50;
    let before = h.copper();
    h.line("Y");
    assert_eq!(h.copper(), before - 100);
}

// A purchase stops at nine lives, one of the add-on's checks on a yes, as the plus-life
// capture shows at the cap.
#[test]
fn a_purchase_is_refused_at_nine_lives() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(9);
    h.line("*");
    h.line("L");
    let mark = h.mark();
    h.line("Y");
    let out = h.text_since(mark);
    assert!(out.contains("You may not purchase any more lives."));
    assert_eq!(h.lives(), 9);
    assert_eq!(h.copper(), 50_000);
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
}

// The copper is checked only after a yes; a short purse buys nothing, as the
// plus-life-purchase capture's `poor.*` connection shows (`You cannot afford to purchase a
// life right now!`).
#[test]
fn a_purchase_is_refused_without_enough_copper() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(4);
    h.set_copper(9_999);
    h.line("*");
    h.line("L");
    let mark = h.mark();
    h.line("Y");
    let out = h.text_since(mark);
    assert!(out.contains("You cannot afford to purchase a life right now!"));
    assert_eq!(h.lives(), 4);
    assert_eq!(h.copper(), 9_999);
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
}

// With no character the price is still shown, then the purchase is refused after the yes; no
// recording reaches a characterless session, so the port's guard is its own.
#[test]
fn a_purchase_without_a_character_is_refused_after_the_price() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.engine.world.session_mut(h.id).unwrap().character = None;
    h.line("*");
    let mark = h.mark();
    h.line("L");
    assert!(
        h.text_since(mark)
            .contains("Are you sure that you wish to continue?")
    );
    let saves = h.saved_characters();
    let mark = h.mark();
    h.line("Y");
    assert!(
        h.text_since(mark)
            .contains("You don't appear to have a MajorMUD character!")
    );
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
    assert_eq!(h.saved_characters(), saves);
}

// Anything but a prefix of yes returns to the menu and charges nothing, as the plus-life
// capture's `N` does.
#[test]
fn answering_no_returns_to_the_menu_and_buys_nothing() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(3);
    h.line("*");
    h.line("L");
    let mark = h.mark();
    h.line("N");
    let out = h.text_since(mark);
    assert!(!out.contains("You have purchased an additional life"));
    assert!(!out.contains("You may not purchase any more lives."));
    assert!(!out.contains("You cannot afford to purchase a life right now!"));
    assert_eq!(h.lives(), 3);
    assert_eq!(h.copper(), 50_000);
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
}

// The life cap and the copper are checked after the confirmation, not before it, as the
// plus-life capture and its 2026-12-08 successor show: `Y` at the cap answers `You may
// not purchase any more lives.`
#[test]
fn the_checks_come_after_the_confirmation() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(9);
    h.set_copper(0);
    h.line("*");
    let mark = h.mark();
    h.line("L");
    let out = h.text_since(mark);
    assert!(out.contains("Are you sure that you wish to continue?"));
    assert!(!out.contains("You may not purchase any more lives."));
    assert!(!out.contains("You cannot afford to purchase a life right now!"));

    let mark = h.mark();
    h.line("Y");
    let out = h.text_since(mark);
    assert!(out.contains("You may not purchase any more lives."));
    assert!(!out.contains("You cannot afford to purchase a life right now!"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
}

// Any case-insensitive prefix of yes continues: the plus-life-purchase capture's `prefix-y`
// and `prefix-ye` connections both buy.
#[test]
fn y_ye_and_yes_all_buy() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(0);
    h.line("*");
    for answer in ["Y", "Ye", "Yes"] {
        h.line("L");
        h.line(answer);
        assert!(
            h.text_since(0)
                .contains("You have purchased an additional life")
        );
    }
    assert_eq!(h.lives(), 3);
    assert_eq!(h.copper(), 20_000);
}

// A zero copper price makes a life free, not unavailable: the port's price is copper only
// (docs/differences.md), so 0 is a real price.
#[test]
fn a_zero_price_is_a_free_life() {
    let mut h = Harness::new(|w| {
        w.config.plus.buy_life = true;
        w.config.plus.life_copper = 0;
    });
    h.set_lives(8);
    h.set_copper(0);
    h.line("*");
    let mark = h.mark();
    h.line("L");
    assert!(h.text_since(mark).contains("0"));
    h.line("Y");
    assert_eq!(h.lives(), 9);
    assert_eq!(h.copper(), 0);
}

// `buy_life` gates the L entry without changing the price: the add-on's `BUYLIFE` is a credit
// price, not a switch (docs/differences.md).
#[test]
fn the_life_option_and_command_are_off_without_buy_life() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = false);
    h.line("*");
    assert!(!h.text_since(0).contains("Purchase an additional Life"));
    let mark = h.mark();
    h.line("L");
    assert!(h.text_since(mark).contains("Invalid Entry!"));
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));
}

// A yes answers and prompts again without repainting the menu; only the `N` decline
// redraws it. plus-life (the cap refusal), plus-life-purchase (the success line) and
// plus-life-purchase-poor (the copper refusal) all show the answer followed by
// `[MUDENT]: ` with no menu, while plus-life's decline repaints the menu.
#[test]
fn a_yes_answers_with_the_prompt_and_a_no_repaints_the_menu() {
    let mut h = Harness::new(|w| w.config.plus.buy_life = true);
    h.set_lives(3);
    h.line("*");
    let mark = h.mark();
    h.line("L");
    assert!(
        h.text_since(mark)
            .contains("Are you sure that you wish to continue?")
    );

    let mark = h.mark();
    h.line("Y");
    let out = h.text_since(mark);
    assert!(out.contains("You have purchased an additional life for your character."));
    assert!(
        !out.contains("1.0e-WG3NT"),
        "the menu is not repainted after a yes: {out}"
    );
    assert!(out.contains("MUDENT"), "the prompt is reprinted: {out}");
    assert_eq!(h.state(), Some(SessionState::Plus(PlusStep::MainMenu)));

    // the decline still repaints the menu
    h.line("L");
    let mark = h.mark();
    h.line("N");
    assert!(
        h.text_since(mark).contains("1.0e-WG3NT"),
        "the decline repaints the menu"
    );
}
