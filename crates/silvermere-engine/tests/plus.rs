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

    fn set_description(&mut self, text: &str, approved: bool) {
        self.engine.world.session_mut(self.id).unwrap().description =
            Some(silvermere_types::records::Description {
                text: text.into(),
                approved,
                updated: 0,
            });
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

// The add-on's charge rules: `plus-describe-approval-charge` records the free unapproved
// re-edit, the save-time deduction and a free abort.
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

// The add-on's charge rule, from `plus-describe-approval-charge`: an unapproved text that
// was already paid for is free to re-edit only while approval is required; with approval off
// the save charges.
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
