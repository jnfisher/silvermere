//! Movement commands: the ten directions ([`cmd_move`]), OPEN, CLOSE, LOCK, DRAG and the
//! entry points the fast tick and the typed-exit stage call (`move_user`, `queued_move`). The
//! bodies live in [`crate::movement`]; this file is the dispatch table's view of them.

use silvermere_rules::spells::MatchKinds;
use silvermere_text::Msg;
use silvermere_types::enums::{Direction, MessageLevel};
use silvermere_types::flags::{PlayerStatus, PlayerStatus2};
use silvermere_types::ids::{RoomKey, SessionId};

use super::cast::{Found, find_action_target};
use super::dispatch::Handled;
use super::parse::{CommandLine, parse_command};
use super::pending::{add_delay, delay_done};
use super::{Cmd, CommandLine as Line};
use crate::items::inventory::show_options;
use crate::movement::doors::{self, no_exits_msg, safe_colliseum};
use crate::movement::exits::{exit_is_available, live_exit, prompt};
use crate::movement::move_user::{get_encumbrance_percent, move_user_with};
use crate::movement::{direction, dirname};
use crate::tell::{Noise, TellBlind, tell_room, tell_user};
use crate::world::World;

/// N, S, E, W, NE, NW, SE, SW, U, D. The move is not made here: with an exit that way the direction
/// goes into `movedir` and the player gets a delay (one tick, two while dragging, one or two more
/// over 66% load, doubled slowed, halved quickened, never below one, one more after two moves in a
/// row); the fast tick carries it out ([`queued_move`]). Moving ends hiding, resting and meditating
/// and leaves the party followed. Held, or over capacity, it is refused; with no exit the player
/// walks into the wall, which the room sees and which ends sneaking. Returns `Wait` (no prompt)
/// when the move was queued.
pub fn cmd_move(world: &mut World, id: SessionId, cmd: Cmd, _line: &CommandLine) -> Handled {
    let Some(dir) = direction(cmd.code() as i16) else {
        return Handled::NotCommand;
    };
    let encumpct = match start_walk(world, id, dir) {
        Ok(e) => e,
        Err(WalkRefused::Gone) => return Handled::NotCommand,
        Err(_) => return Handled::Done,
    };
    // the move is queued with its delay
    let debug = world
        .session(id)
        .is_some_and(|s| s.flags.debug != silvermere_types::enums::DebugLevel::Off);
    let Some(plr) = world.session_mut(id).and_then(|s| s.character.as_mut()) else {
        return Handled::NotCommand;
    };
    plr.moves = plr.moves.wrapping_add(1);
    let dragging = plr.status.contains(PlayerStatus::DRAGGING);
    let mut delay: i32 = if dragging { 2 } else { 1 };
    if encumpct > 66 {
        delay += if dragging { 2 } else { 1 };
    }
    if plr.status2.contains(PlayerStatus2::SLOWED) {
        delay *= 2;
    }
    if plr.status2.contains(PlayerStatus2::QUICKENED) {
        delay /= 2;
    }
    if delay < 1 {
        delay = 1;
    }
    if plr.moves > 2 {
        delay += 1;
    }
    plr.movedir = dir.code() as i16;
    if debug {
        tell_user(
            world,
            id,
            Msg::MoveDelayDebug {
                delay: i64::from(delay),
            },
        );
    }
    add_delay(world, id, u8::try_from(delay).unwrap_or(u8::MAX));
    Handled::Wait
}

/// Why a walk didn't start ([`start_walk`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkRefused {
    /// The player isn't in the game.
    Gone,
    /// Held.
    Held,
    /// No exit that way: they walked into the wall.
    NoExit,
    /// Over their carrying capacity.
    Heavy,
}

/// A walk's start, typed or a script's: hiding, resting and meditating end; held, there's
/// no exit (the player walks into the wall, which the room sees and which ends sneaking) or
/// over capacity, it's refused with the stock line; walking away leaves the party followed.
/// Returns the player's encumbrance in percent.
fn start_walk(world: &mut World, id: SessionId, dir: Direction) -> Result<i16, WalkRefused> {
    let Some(plr) = world.session_mut(id).and_then(|s| s.character.as_mut()) else {
        return Err(WalkRefused::Gone);
    };
    plr.hidden = 0;
    plr.status.remove(PlayerStatus::RESTING);
    plr.status2.remove(PlayerStatus2::MEDITATING);
    let name = plr.firstname.clone();
    let room = RoomKey {
        map: plr.map,
        room: plr.room,
    };
    if plr.status2.contains(PlayerStatus2::HELD) {
        tell_user(world, id, Msg::CantMoveHeld);
        return Err(WalkRefused::Held);
    }
    if !exit_is_available(world, room, dir) {
        // no exit: into the wall
        tell_user(world, id, Msg::NoExitClr);
        let wall = Msg::RanIntoWall {
            who: name,
            dir: dirname(world, dir),
        };
        tell_room(
            world,
            room,
            [Some(id), None],
            Noise::Medium,
            TellBlind::Sight,
            true,
            None,
            &wall,
        );
        let sneaking = world
            .session(id)
            .and_then(|s| s.player())
            .is_some_and(|p| p.status.contains(PlayerStatus::SNEAKING));
        if sneaking {
            tell_user(world, id, Msg::NoLongerSneaking);
            if let Some(p) = world.session_mut(id).and_then(|s| s.character.as_mut()) {
                p.status.remove(PlayerStatus::SNEAKING);
            }
        }
        return Err(WalkRefused::NoExit);
    }
    // walking away leaves the party being followed
    if world.session(id).is_some_and(|s| s.party.leader.is_some()) {
        crate::party::remove_from_group(world, id);
        if let Some(s) = world.session_mut(id) {
            s.party.leader = None;
        }
    }
    let sneaking = world
        .session(id)
        .and_then(|s| s.player())
        .is_some_and(|p| p.status.contains(PlayerStatus::SNEAKING));
    if sneaking {
        tell_user(world, id, Msg::MoveSneaking);
    }
    // over capacity
    let encumpct = get_encumbrance_percent(world, id);
    if encumpct > 100 {
        tell_user(world, id, Msg::MoveTooHeavyAnywhere);
        return Err(WalkRefused::Heavy);
    }
    Ok(encumpct)
}

/// A script's walk (`p:walk`): [`cmd_move`]'s start, then the move made at once instead of
/// queued (a drag for a player dragging someone, a sneak for one sneaking, as a typed move
/// that comes due), then a leader's followers after them, all at once. Returns the way they went, or why
/// not: `"held"`, `"no_exit"`, `"heavy"`, `"closed"` or `"locked"` (a door, gate or keyed
/// exit) or `"refused"` (anything else the move itself stopped: an exit's rule, a room
/// hook). The player has been told the stock line.
pub fn script_walk(
    world: &mut World,
    id: SessionId,
    dir: Direction,
) -> Result<Direction, &'static str> {
    if !world.is_in_game(id) {
        return Err("gone");
    }
    match start_walk(world, id, dir) {
        Ok(_) => {}
        Err(WalkRefused::Gone) => return Err("gone"),
        Err(WalkRefused::Held) => return Err("held"),
        Err(WalkRefused::NoExit) => return Err("no_exit"),
        Err(WalkRefused::Heavy) => return Err("heavy"),
    }
    let Some(from) = world.session(id).and_then(|s| s.room_key()) else {
        return Err("gone");
    };
    let code = dir.code() as i16;
    if queued_move(world, id, code) {
        // every follower now, not only those the stock step moves at once
        crate::party::follow_all_now(world, id, code);
        return Ok(dir);
    }
    use silvermere_types::records::{ExitParams, Lock};
    let lock = crate::movement::exits::live_exit(world, from, dir).and_then(|e| match e.params() {
        ExitParams::Door(d) | ExitParams::Gate(d) => Some(d.lock),
        ExitParams::Key(k) => Some(k.lock),
        _ => None,
    });
    Err(match lock {
        Some(Lock::Locked) => "locked",
        Some(Lock::Open) | None => "refused",
        Some(_) => "closed",
    })
}

/// OPEN: [`doors::cmd_open`].
pub fn cmd_open(world: &mut World, id: SessionId, _cmd: Cmd, line: &CommandLine) -> Handled {
    doors::cmd_open(world, id, line)
}

/// CLOSE: [`doors::cmd_close`].
pub fn cmd_close(world: &mut World, id: SessionId, _cmd: Cmd, line: &CommandLine) -> Handled {
    doors::cmd_close(world, id, line)
}

/// LOCK: [`doors::cmd_lock`].
pub fn cmd_lock(world: &mut World, id: SessionId, _cmd: Cmd, line: &CommandLine) -> Handled {
    doors::cmd_lock(world, id, line)
}

/// DRAG alone lets go; DRAG {name} takes hold of a player in the room who is down (hit points at or
/// below 0); DRAG {name} {direction} takes hold and queues the move for the fast tick. A player
/// already dragged, or hidden from a dragger without See Hidden, cannot be taken; nobody is dragged
/// out of a colliseum under the arena-safe option; a healthy target, the room and (at message level
/// High) the target hear of the attempt.
///
/// The name is matched by prefix against the players in the room (the full action target
/// search is T-027's; its "which one?" list for several matches is not here, the first match is
/// taken).
pub fn cmd_drag(world: &mut World, id: SessionId, _cmd: Cmd, line: &CommandLine) -> Handled {
    let Some(plr) = world.session_mut(id).and_then(|s| s.character.as_mut()) else {
        return Handled::NotCommand;
    };
    plr.status.remove(PlayerStatus::RESTING);
    plr.status2.remove(PlayerStatus2::MEDITATING);
    let name = plr.firstname.clone();
    let room = RoomKey {
        map: plr.map,
        room: plr.room,
    };
    let dragging_flag = plr.status.contains(PlayerStatus::DRAGGING);
    let see_hidden = plr.status.contains(PlayerStatus::SEEHIDDEN);
    if line.argc() == 1 {
        if dragging_flag {
            // let go (the dragging link itself is left as it is, sic)
            let victim = world.session(id).and_then(|s| s.party.dragging);
            let who = victim
                .and_then(|v| world.session(v))
                .and_then(|s| s.player())
                .map_or(String::new(), |p| p.firstname.clone());
            tell_user(world, id, Msg::DragRelease { who });
            if let Some(p) = world.session_mut(id).and_then(|s| s.character.as_mut()) {
                p.status.remove(PlayerStatus::DRAGGING);
            }
        }
        return Handled::Done;
    }
    // the rest of the line names another player in the room
    let kinds = MatchKinds {
        users: true,
        not_self: true,
        ..MatchKinds::default()
    };
    let target = match find_action_target(world, id, line.rest_from(1), kinds) {
        // several fit: the "which one?" list is kept
        Found::Multiple(_, names) => {
            show_options(world, id, &names);
            return Handled::Done;
        }
        Found::User(s) => Some(s),
        _ => None,
    };
    let Some(tgt) = target else {
        tell_user(world, id, Msg::DragSyntax);
        return Handled::Done;
    };
    if let Some(p) = world.session_mut(id).and_then(|s| s.character.as_mut()) {
        p.status.remove(PlayerStatus::SNEAKING);
        p.hidden = 0;
    }
    let Some(tplr) = world.session(tgt).and_then(|s| s.player()).cloned() else {
        return Handled::Done;
    };
    // is the target dragged by someone already?
    let being_dragged = tplr.hp <= 0
        && world.session_ids().into_iter().any(|o| {
            world.is_in_game(o)
                && world.session(o).is_some_and(|s| {
                    s.party.dragging == Some(tgt)
                        && s.player()
                            .is_some_and(|p| p.status.contains(PlayerStatus::DRAGGING))
                })
        });
    if being_dragged {
        tell_user(
            world,
            id,
            Msg::DragAlready {
                who: tplr.firstname.clone(),
            },
        );
        return Handled::Done;
    }
    if tplr.hidden != 0 && !see_hidden {
        tell_user(world, id, Msg::DragSyntaxHidden);
        return Handled::Done;
    }
    if tplr.hp > 0 {
        // a healthy target
        tell_user(
            world,
            id,
            Msg::DragTooHealthy {
                who: tplr.firstname.clone(),
            },
        );
        if tplr.msglevel == MessageLevel::High {
            tell_user(world, tgt, Msg::DragTriedYou { who: name.clone() });
            prompt(world, tgt);
        }
        let line = Msg::DragAttempted {
            who: name,
            target: tplr.firstname.clone(),
        };
        tell_room(
            world,
            room,
            [Some(id), Some(tgt)],
            Noise::High,
            TellBlind::All,
            true,
            None,
            &line,
        );
        return Handled::Done;
    }
    // down and helpless; a direction after the name?
    let dir_word = (line.argc() > 2)
        .then(|| parse_command(line.arg(2)))
        .flatten();
    match dir_word {
        Some(cmd) => {
            let Some(dir) = direction(cmd.code() as i16) else {
                // a word parse_command knows that is no direction: nothing
                return Handled::Done;
            };
            if safe_colliseum(world, room) {
                tell_user(world, id, Msg::DragColliseum);
                return Handled::Done;
            }
            if live_exit(world, room, dir).is_some_and(|e| e.target.0 != 0) {
                if let Some(s) = world.session_mut(id) {
                    s.party.dragging = Some(tgt);
                    if let Some(p) = s.character.as_mut() {
                        p.status |= PlayerStatus::DRAGGING;
                    }
                }
                if delay_done(world, id) {
                    add_delay(world, id, 1);
                }
                if let Some(p) = world.session_mut(id).and_then(|s| s.character.as_mut()) {
                    p.movedir = dir.code() as i16;
                }
                Handled::Wait
            } else {
                tell_user(world, id, no_exits_msg(world, dir));
                Handled::Done
            }
        }
        None => {
            if safe_colliseum(world, room) {
                tell_user(world, id, Msg::DragColliseum);
            } else {
                if let Some(s) = world.session_mut(id) {
                    s.party.dragging = Some(tgt);
                    if let Some(p) = s.character.as_mut() {
                        p.status |= PlayerStatus::DRAGGING;
                    }
                }
                tell_user(
                    world,
                    id,
                    Msg::NowDragging {
                        who: tplr.firstname,
                    },
                );
            }
            Handled::Done
        }
    }
}

/// The move itself, a plain call. Returns whether the player ended up in another room.
pub fn move_user(world: &mut World, id: SessionId, dir: i16, how: i32) -> bool {
    crate::movement::move_user(world, id, dir, how)
}

/// The queued move of `fast_update_character`: a drag when the player drags someone who
/// is still in the game, else a sneak for a sneaking player, else a plain move; the drag
/// ends when its victim is gone.
pub fn queued_move(world: &mut World, id: SessionId, dir: i16) -> bool {
    let Some(s) = world.session(id) else {
        return false;
    };
    let Some(plr) = s.player() else {
        return false;
    };
    let victim = s.party.dragging.filter(|v| world.is_in_game(*v));
    if plr.status.contains(PlayerStatus::DRAGGING) && victim.is_some() {
        // a drag
        return move_user_with(world, id, dir, 2, false, victim);
    }
    let sneaking = plr.status.contains(PlayerStatus::SNEAKING);
    if let Some(s) = world.session_mut(id) {
        s.party.dragging = None;
        if let Some(p) = s.character.as_mut() {
            p.status.remove(PlayerStatus::DRAGGING);
        }
    }
    if sneaking {
        // a sneak
        return move_user_with(world, id, dir, 1, true, None);
    }
    move_user_with(world, id, dir, 0, false, None)
}

/// The followers on lower session ids move after their leader (move type 3); one who is down or
/// cannot follow leaves the party ([`crate::party::follow_step`]).
pub fn followers_move(world: &mut World, leader: SessionId, dir: i16) {
    crate::party::follow_step(world, leader, dir);
}

#[allow(dead_code)]
type LineAlias = Line;
