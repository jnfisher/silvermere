//! Saving a character: [`save_player`], [`delete_player`] and the round-robin sweep
//! [`save_characters`].
//!
//! A save is a [`PersistRequest::Character`] on the persistence channel, keyed by account
//! (an account has one character); the persistence worker upserts it. Every account may
//! save: the "unpaid accounts may not save" rule (`PS_PAYING`) is not carried.
//!
//! # Save points
//!
//! A character is saved at these 30 places. Each is a [`SavePoint`]; the card that
//! carries the caller calls [`save_at`] there.
//!
//! | Save point | When |
//! |---|---|
//! | `AddonLife` | an add-on gave a life |
//! | `AddonWealth` | an add-on changed the coins |
//! | `OutOfCreditsSlow` | out of credits, leaving (slow cycle) |
//! | `OutOfCreditsExempt` | out of credits, leaving (exempt-credit deduction) |
//! | `QuitMeditation` | the `QUIT` meditation ended |
//! | `Sweep` | the save sweep ([`save_characters`]) |
//! | `GangLeave` | left a gang (`LEAVE`) |
//! | `GangJoinCommand` | joined a gang (`JOIN`) |
//! | `TrainStats` | `TRAIN STATS`, before the editor opens |
//! | `GiveCoinsGiver`, `GiveCoinsReceiver` | gave coins (giver, then receiver) |
//! | `GiveItemGiver`, `GiveItemReceiver` | gave an item (giver, then receiver) |
//! | `PageToggle` | `PAGE` toggled |
//! | `NameValidated` | the new name was validated |
//! | `EnterRealm` | entered the realm |
//! | `MainMenu` | back at the main menu |
//! | `Logoff` | logoff ([`crate::session::on_logoff`]) |
//! | `HangupFirst` | hang-up, first save |
//! | `HangupLeave` | hang-up, after leaving the realm |
//! | `GangJoin` | joined a gang |
//! | `GangLeaderPaid` | gang leader paid |
//! | `ShareReceiver`, `ShareGroup`, `ShareSharer` | shared coins (each receiver, the group, the sharer) |
//! | `SysopRefreshUsers`, `SysopRefreshNone` | the sysop's user refresh |
//! | `DeathWithLives` | died with lives left |
//! | `BankDeposit` | bank deposit |
//! | `BankWithdraw` | bank withdrawal |
//!
//! Two more points write the record without a full save: the one-time race and class
//! change update the stored record in place from the main menu. Here they are
//! [`SavePoint::RaceChange`] and [`SavePoint::ClassChange`], through the same [`save_at`].
//!
//! The deleting deaths call [`delete_player`] instead, through
//! [`super::profile::retire`].

use silvermere_types::flags::PlayerSettings;
use silvermere_types::ids::{AccountId, SessionId};
use silvermere_types::records::Character;

use crate::event_loop::{EngineOutput, PersistRequest};
use crate::world::World;

/// The places a character is saved (the table in the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SavePoint {
    AddonLife,
    AddonWealth,
    OutOfCreditsSlow,
    OutOfCreditsExempt,
    QuitMeditation,
    Sweep,
    GangLeave,
    GangJoinCommand,
    TrainStats,
    GiveCoinsGiver,
    GiveCoinsReceiver,
    GiveItemGiver,
    GiveItemReceiver,
    PageToggle,
    NameValidated,
    EnterRealm,
    MainMenu,
    Logoff,
    HangupFirst,
    HangupLeave,
    GangJoin,
    GangLeaderPaid,
    ShareReceiver,
    ShareGroup,
    ShareSharer,
    SysopRefreshUsers,
    SysopRefreshNone,
    DeathWithLives,
    BankDeposit,
    BankWithdraw,
    RaceChange,
    ClassChange,
}

impl SavePoint {
    /// Every save point, in the order of the module doc's table.
    pub const ALL: [SavePoint; 32] = [
        SavePoint::AddonLife,
        SavePoint::AddonWealth,
        SavePoint::OutOfCreditsSlow,
        SavePoint::OutOfCreditsExempt,
        SavePoint::QuitMeditation,
        SavePoint::Sweep,
        SavePoint::GangLeave,
        SavePoint::GangJoinCommand,
        SavePoint::TrainStats,
        SavePoint::GiveCoinsGiver,
        SavePoint::GiveCoinsReceiver,
        SavePoint::GiveItemGiver,
        SavePoint::GiveItemReceiver,
        SavePoint::PageToggle,
        SavePoint::NameValidated,
        SavePoint::EnterRealm,
        SavePoint::MainMenu,
        SavePoint::Logoff,
        SavePoint::HangupFirst,
        SavePoint::HangupLeave,
        SavePoint::GangJoin,
        SavePoint::GangLeaderPaid,
        SavePoint::ShareReceiver,
        SavePoint::ShareGroup,
        SavePoint::ShareSharer,
        SavePoint::SysopRefreshUsers,
        SavePoint::SysopRefreshNone,
        SavePoint::DeathWithLives,
        SavePoint::BankDeposit,
        SavePoint::BankWithdraw,
        SavePoint::RaceChange,
        SavePoint::ClassChange,
    ];
}

/// Saves the session's character. Nothing is written for an empty session, a character
/// not yet created, or one whose name is
/// not validated (`PS_VALIDATED`); otherwise the record goes to the persistence channel.
/// Returns whether a request was queued.
pub fn save_player(world: &mut World, id: SessionId) -> bool {
    let Some(s) = world.sessions.get_mut(&id) else {
        return false;
    };
    if !s.created {
        return false;
    }
    let Some(account) = s.account.as_ref().map(|a| a.id) else {
        return false;
    };
    // the session's `dragging` is the live one once the record has been loaded into the
    // session (it stays so at the main menu, until `clear_player`); a record saved before that
    // (character creation) keeps its own
    let dragging = s.party.loaded.then(|| s.party.record_dragging());
    let Some(c) = s.character.as_mut() else {
        return false;
    };
    if c.userid.is_empty() || !c.settings.contains(PlayerSettings::VALIDATED) {
        return false;
    }
    if let Some(d) = dragging {
        c.dragging = d;
    }
    let character = Box::new(c.clone());
    queue_character(world, account, character);
    true
}

/// A character write or deletion the engine queued and the store has not acknowledged
/// ([`World::queued_characters`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedCharacter {
    /// Its place among every character write and deletion the engine queued, from 1
    /// ([`World::character_writes`]).
    pub seq: u64,
    /// The record written, `None` for a deletion.
    pub record: Option<Box<Character>>,
}

/// Queues a write of the account's character row and keeps the record as the one a login
/// or an offline reader for the account starts from until the store acknowledges it
/// ([`World::queued_characters`], T-075, T-088).
pub fn queue_character(world: &mut World, account: AccountId, character: Box<Character>) {
    remember(world, account, Some(character.clone()));
    world
        .outbox
        .push(EngineOutput::Persist(PersistRequest::Character {
            account,
            character,
        }));
}

/// Queues the deletion of the account's character row; a login or an offline reader for
/// the account before the deletion lands sees no character ([`World::queued_characters`],
/// T-075, T-088).
pub fn queue_character_delete(world: &mut World, account: AccountId) {
    remember(world, account, None);
    world
        .outbox
        .push(EngineOutput::Persist(PersistRequest::DeleteCharacter {
            account,
        }));
}

fn remember(world: &mut World, account: AccountId, record: Option<Box<Character>>) {
    world.character_writes += 1;
    let seq = world.character_writes;
    world
        .queued_characters
        .insert(account, QueuedCharacter { seq, record });
}

/// The store's acknowledgement (T-088): the first `written` character writes and
/// deletions the engine queued are committed, so a read of the store now sees them. Each
/// account whose last queued write is among them no longer needs its queued record; one
/// with a newer write queued keeps it.
///
/// A login's character is read by the gate before the engine sees the login, so a read
/// made before the commit can still be on its way. Every such login belongs to a session
/// in the login dialogue now (it connected before the read, and so before this
/// acknowledgement): the records are dropped once each of those sessions has logged in
/// (taking its record, [`crate::state::login::logged_in`]) or gone
/// ([`settle_characters_written`]).
///
/// This rests on one ordering: a connection's `Connected` reaches the engine (net and
/// bridge to engine) before the store's acknowledgement of a commit that the gate's read
/// for it preceded (store to engine). The connection is opened before its login dialogue
/// starts, the read comes after the dialogue, and the acknowledgement after the commit.
pub fn on_characters_written(world: &mut World, written: u64) {
    let waiting: Vec<SessionId> = world
        .sessions
        .iter()
        .filter(|(_, s)| in_login_dialogue(s))
        .map(|(id, _)| *id)
        .collect();
    world.characters_written.push((written, waiting));
    settle_characters_written(world);
}

/// A connection the gate is still logging in: no account bound yet, at the state a new
/// or relogging session waits in.
fn in_login_dialogue(s: &crate::player_session::PlayerSession) -> bool {
    s.account.is_none() && s.state == silvermere_types::enums::SessionState::Start
}

/// Applies the latest acknowledgement whose logins in progress are all done (each fast
/// tick and each acknowledgement): the queued records it covers are dropped, and the
/// acknowledgements before it are settled with it.
pub fn settle_characters_written(world: &mut World) {
    let in_dialogue = |id: &SessionId| world.sessions.get(id).is_some_and(in_login_dialogue);
    let Some(i) = world
        .characters_written
        .iter()
        .rposition(|(_, waiting)| !waiting.iter().any(in_dialogue))
    else {
        return;
    };
    let written = world.characters_written[i].0;
    world.characters_written.drain(..=i);
    world.queued_characters.retain(|_, q| q.seq > written);
}

/// What an offline reader takes for the account's character (T-088), so it sees every
/// save already made: the record queued for the account if
/// the store has not acknowledged it, else the stored row it read. `None` when the account
/// has no character, or its deletion is queued.
pub fn queued_or_stored(
    world: &World,
    account: AccountId,
    stored: Option<Character>,
) -> Option<Character> {
    match world.queued_characters.get(&account) {
        Some(q) => q.record.as_deref().cloned(),
        None => stored,
    }
}

/// [`queued_or_stored`] over a store's read of every character with its account: queued
/// records replace their rows, queued deletions drop them, and a queued record whose row
/// the read did not find (a first save still on its way) is added, in account order.
pub fn with_queued(
    world: &World,
    rows: Vec<(AccountId, Character)>,
) -> Vec<(AccountId, Character)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out: Vec<(AccountId, Character)> = rows
        .into_iter()
        .filter_map(|(account, c)| {
            seen.insert(account);
            queued_or_stored(world, account, Some(c)).map(|c| (account, c))
        })
        .collect();
    let mut added: Vec<(AccountId, Character)> = world
        .queued_characters
        .iter()
        .filter(|(a, _)| !seen.contains(*a))
        .filter_map(|(a, q)| q.record.as_deref().map(|c| (*a, c.clone())))
        .collect();
    added.sort_by_key(|(a, _)| *a);
    out.extend(added);
    out
}

/// [`save_player`] at one of the save points; the site is logged.
pub fn save_at(world: &mut World, id: SessionId, point: SavePoint) -> bool {
    let saved = save_player(world, id);
    tracing::trace!(?id, ?point, saved, "save_player");
    saved
}

/// Deletes the character and clears the session's record: the account's character row is deleted
/// and the session holds no character.
pub fn delete_player(world: &mut World, id: SessionId) {
    let Some(s) = world.sessions.get_mut(&id) else {
        return;
    };
    let account = s.account.as_ref().map(|a| a.id);
    s.character = None;
    s.created = false;
    // The registry is keyed by first name, so it does not follow the account the way the
    // description does: the next character on this channel starts with no cache until its
    // own name is loaded (`RegistryLoad`). Leaving the old row here would show it, and
    // save it, under the new name.
    s.registry = None;
    s.registry_loaded = false;
    s.registry_edit_pending = false;
    s.invalidate_registry_load();
    s.registry_draft = None;
    s.registry_field = None;
    s.registry_empty_reported = false;
    // `clear_player` zeroes the whole record, `dragging` with it: whoever is made next on
    // this channel starts from 0, not from this session's value
    s.party = crate::party::Party::default();
    if let Some(account) = account {
        queue_character_delete(world, account);
    }
}

/// The save sweep: every character in the game is saved. (The game saved a few each
/// sweep, round-robin, to spare a slow machine.)
pub fn save_characters(world: &mut World) {
    let ids: Vec<SessionId> = (0..world.ids.max())
        .map(SessionId)
        .filter(|&id| world.is_in_game(id))
        .collect();
    for id in ids {
        save_at(world, id, SavePoint::Sweep);
    }
}
