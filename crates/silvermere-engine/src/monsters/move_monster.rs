//! [`move_monster`]: a monster through an exit, with the gates of its own movement (held,
//! slowed, knocked down, group discipline, the room-group rule, the exit kinds and traps),
//! the departure and arrival lines, the noise next door and a group leader's followers;
//! [`pick_valid_random_direction`] and [`dir_monster_travelling_coord`] for the wanderers
//! and hunters.
//!
//! Called by the medium and fast monster passes ([`super::following`]), by
//! `handle_following_monsters` when a player walks out (through
//! `movement::MonsterHooks`), and by T-036's hunting, with the arguments (monster,
//! direction, causing player, follow).

use silvermere_rules::spawn;
use silvermere_text::Msg;
use silvermere_types::enums::{Ability, Direction, ExitType, GroupRole, MonsterType, RoomType};
use silvermere_types::flags::{ActiveMonsterFlags, RoomFlags};
use silvermere_types::ids::{ActiveMonsterId, RoomId, RoomKey, SessionId};
use silvermere_types::records::{ActiveMonster, ExitParams, KnownMonster, Lock, TrapState};
use silvermere_types::sizes::{NAMTRAIL, NDIRS, NROOMMONS};

use super::active::{add_monster_to_room, save_room, take_monster_from_room};
use super::monster_has_ability;
use crate::display::movement_noise::display_entry_movement;
use crate::movement::dirname;
use crate::movement::exits::{live_exit, tell_room_all};
use crate::scheduler::Rng;
use crate::tell::tell_user;
use crate::world::World;

/// What [`move_monster`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// 0: it stayed.
    No,
    /// 1: it moved.
    Yes,
    /// 2: no such active monster.
    NoSuch,
}

/// Why a monster didn't move ([`walk_monster`]; [`move_monster`] answers [`Moved::No`]
/// for each but [`Refused::Gone`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No such active monster.
    Gone,
    /// Held (Hold Person).
    Held,
    /// Slowed, and it lost the roll.
    Slowed,
    /// Knocked down: getting up took the move.
    Down,
    /// A group member waiting for its leader.
    Waiting,
    /// A stationary monster: it never moves.
    Stationary,
    /// No exit that way (or none to try).
    NoExit,
    /// The room past the exit is another area's.
    Area,
    /// A shut door or gate.
    Closed,
    /// A locked door, gate or keyed exit.
    Locked,
    /// An exit a monster can't take (map change, spell, toll, item, hidden, remote).
    Special,
    /// The room past the exit has no room for it.
    Full,
}

impl Refused {
    /// The word scripts are given.
    pub fn word(self) -> &'static str {
        match self {
            Refused::Gone => "gone",
            Refused::Held => "held",
            Refused::Slowed => "slowed",
            Refused::Down => "down",
            Refused::Waiting => "waiting",
            Refused::Stationary => "stationary",
            Refused::NoExit => "no_exit",
            Refused::Area => "refused",
            Refused::Closed => "closed",
            Refused::Locked => "locked",
            Refused::Special => "special",
            Refused::Full => "full",
        }
    }

    fn moved(self) -> Moved {
        match self {
            Refused::Gone => Moved::NoSuch,
            _ => Moved::No,
        }
    }
}

/// How a script moves a monster ([`walk_monster`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WalkOpts {
    /// A push: held, slowed, knocked down or waiting for a leader, it goes anyway (a
    /// stationary monster still never moves), and its group stays.
    pub forced: bool,
    /// No departure or arrival lines and no noise next door: the script prints its own.
    pub quiet: bool,
    /// Whether a leader's group follows: by default a walk's does and a push's doesn't.
    pub followers: Option<bool>,
}

/// The medium pass's wander with no usable exit: the game moves the monster
/// through exit -1, which reads no real room, so everything before the exit
/// look-up still happens (the look-up by number, Hold, the Slowness roll,
/// getting up, waiting for a leader) and the monster stays.
pub fn move_monster_nowhere(world: &mut World, monnum: ActiveMonsterId) -> Moved {
    match before_exit(world, monnum, false) {
        Ok(_) => Moved::No,
        Err(why) => why.moved(),
    }
}

/// `move_monster` up to the exit: the monster and the room it starts in, or
/// why it does not move.
fn before_exit(
    world: &mut World,
    monnum: ActiveMonsterId,
    follow: bool,
) -> Result<(ActiveMonster, KnownMonster, RoomKey), Refused> {
    let (mon, kmon, start) = the_monster(world, monnum)?;
    // held: never; slowed: half the time
    if monster_has_ability(world, &mon, Ability::HoldPerson) {
        return Err(Refused::Held);
    }
    if monster_has_ability(world, &mon, Ability::Slowness) && world.rng.range(0, 100) < 50 {
        return Err(Refused::Slowed);
    }
    // knocked down: getting up takes the turn
    if mon.flags.contains(ActiveMonsterFlags::DOWN) {
        if let Some(m) = world.active_monsters.by_number_mut(monnum) {
            m.downrounds -= 1;
            if m.downrounds <= 0 {
                m.flags.remove(ActiveMonsterFlags::DOWN);
            }
        }
        return Err(Refused::Down);
    }
    // a group member on its own waits for a leader of its group here; a
    // leader waits for a higher-level leader of its group
    if !follow && matches!(mon.grouprole, GroupRole::Follower | GroupRole::Leader) {
        let isleader = mon.grouprole == GroupRole::Leader;
        let Some(slots) = world.room_state.get(&start).map(|s| s.monsters) else {
            return Err(Refused::Waiting);
        };
        for other in slots.into_iter().take(NROOMMONS) {
            if other.0 == 0 || other == monnum {
                continue;
            }
            let Some(o) = world.active_monsters.by_number(other) else {
                continue;
            };
            if o.grouprole == GroupRole::Leader
                && (!isleader || o.level > kmon.level)
                && world
                    .monsters
                    .get(&o.knownnum)
                    .is_some_and(|k| k.group == kmon.group)
            {
                return Err(Refused::Waiting);
            }
        }
        // the loop's look-ups over, the monster is looked up again, as in the game
        if world.active_monsters.by_number(monnum).is_none() {
            return Err(Refused::Waiting);
        }
    }
    // stationary monsters never move
    if mon.grouprole == GroupRole::Stationary {
        return Err(Refused::Stationary);
    }
    Ok((mon, kmon, start))
}

/// The monster, its kind and the room it's in.
fn the_monster(
    world: &World,
    monnum: ActiveMonsterId,
) -> Result<(ActiveMonster, KnownMonster, RoomKey), Refused> {
    let Some(mon) = world.active_monsters.by_number(monnum).cloned() else {
        return Err(Refused::Gone);
    };
    let Some(kmon) = world.monsters.get(&mon.knownnum).cloned() else {
        // a monster of a kind the world lacks stays where it is
        return Err(Refused::NoExit);
    };
    let start = RoomKey {
        map: mon.map,
        room: mon.room,
    };
    Ok((mon, kmon, start))
}

/// A script moves a monster ([design/lua-movement.md](../../../../design/lua-movement.md)):
/// through the first of `dirs` it can take, tried in order, answering the way it went or
/// why it didn't. A walk is [`move_monster`]'s, rules and lines and followers; a push
/// (`opts.forced`) skips what belongs to the monster (held, slowed, knocked down, waiting
/// for a leader) but keeps what belongs to the exit and the room, and still never moves a
/// stationary monster. The monster's own state is looked at once, however many exits are
/// tried.
pub fn walk_monster(
    world: &mut World,
    monnum: ActiveMonsterId,
    dirs: &[Direction],
    opts: WalkOpts,
) -> Result<Direction, Refused> {
    let (mon, kmon, start) = if opts.forced {
        let found = the_monster(world, monnum)?;
        if found.0.grouprole == GroupRole::Stationary {
            return Err(Refused::Stationary);
        }
        found
    } else {
        before_exit(world, monnum, false)?
    };
    let followers = opts.followers.unwrap_or(!opts.forced);
    let mut why = Refused::NoExit;
    for &dir in dirs {
        match through_exit(world, monnum, &mon, start, dir, None, opts.quiet) {
            Ok(()) => {
                if followers && mon.grouprole == GroupRole::Leader {
                    take_followers(world, start, dir, None, &kmon);
                }
                return Ok(dir);
            }
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// A monster moves through an exit. `usrnum` is the player who caused the move (`None`:
/// none); `follow` is set for a member moving after its group leader.
pub fn move_monster(
    world: &mut World,
    monnum: ActiveMonsterId,
    dir: Direction,
    usrnum: Option<SessionId>,
    follow: bool,
) -> Moved {
    let (mon, kmon, start) = match before_exit(world, monnum, follow) {
        Ok(m) => m,
        Err(why) => return why.moved(),
    };
    if let Err(why) = through_exit(world, monnum, &mon, start, dir, usrnum, false) {
        return why.moved();
    }
    // a leader that moved on its own takes its group along
    if !follow && mon.grouprole == GroupRole::Leader {
        take_followers(world, start, dir, usrnum, &kmon);
    }
    Moved::Yes
}

/// `move_monster` from the exit on: the exit's kind, the room past it, the move and its
/// lines (none when `quiet`).
fn through_exit(
    world: &mut World,
    monnum: ActiveMonsterId,
    mon: &ActiveMonster,
    start: RoomKey,
    dir: Direction,
    usrnum: Option<SessionId>,
    quiet: bool,
) -> Result<(), Refused> {
    let Some(exit) = live_exit(world, start, dir) else {
        return Err(Refused::NoExit);
    };
    if exit.target.0 == 0 {
        return Err(Refused::NoExit);
    }
    let to = RoomKey {
        map: mon.map,
        room: exit.target,
    };
    let Some(torm) = world.room(to).cloned() else {
        return Err(Refused::NoExit);
    };
    // monsters keep to rooms of their own group. An Angel may go into another group's
    // room only when it has no flags at all and is no Colliseum (sic, as the original
    // moves Angels), and that is kept. A Quest monster goes anywhere; a Guard only into
    // RF_PATROL rooms and never through a Block Guard exit.
    if torm.mongroup != mon.montype.code() as i16 {
        // the room's flags as they are now: "specific monster alive" is the live state
        let mut flags = torm.flags - RoomFlags::SPECALIVE;
        if world.room_state.get(&to).is_some_and(|s| s.specalive) {
            flags |= RoomFlags::SPECALIVE;
        }
        let sic_noflags = flags.is_empty();
        let angel_may = mon.montype == MonsterType::Angel
            && sic_noflags
            && torm.room_type != RoomType::Colliseum;
        if !angel_may && mon.montype != MonsterType::Quest {
            if mon.montype != MonsterType::Guard {
                return Err(Refused::Area);
            }
            if !torm.flags.contains(RoomFlags::PATROL) {
                return Err(Refused::Area);
            }
            // the Block Guard rule: only here, for a guard leaving its group; other
            // monsters take the exit as a plain one
            if exit.kind == ExitType::BlockGuard {
                return Err(Refused::Area);
            }
        }
    }
    // the kind of exit
    let trap_damage = |rng: &mut crate::scheduler::SeededRng, damage: u32| -> i16 {
        let p1 = i32::try_from(damage).unwrap_or(i32::MAX);
        rng.range(p1 / 2, p1.saturating_add(1)) as i16
    };
    let springs = |s: TrapState| {
        matches!(
            s,
            TrapState::Armed | TrapState::Hidden | TrapState::ArmedThrows
        )
    };
    match exit.params() {
        ExitParams::Trap(t) if springs(t.state) => {
            let d = trap_damage(&mut world.rng, t.damage);
            if let Some(m) = world.active_monsters.by_number_mut(monnum) {
                m.hp = m.hp.wrapping_sub(d);
            }
        }
        ExitParams::SpellTrap(t) if springs(t.state) => {
            // (sic) the spell number is taken as the damage, as for a Trap
            let d = trap_damage(&mut world.rng, t.spell as u32);
            if let Some(m) = world.active_monsters.by_number_mut(monnum) {
                m.hp = m.hp.wrapping_sub(d).max(0);
            }
        }
        ExitParams::Key(k) if k.lock != Lock::Open && mon.montype != MonsterType::Quest => {
            return Err(shut(k.lock));
        }
        ExitParams::Gate(d) | ExitParams::Door(d)
            if d.lock != Lock::Open
                && !matches!(mon.montype, MonsterType::Guard | MonsterType::Quest) =>
        {
            return Err(shut(d.lock));
        }
        ExitParams::Spell
        | ExitParams::Item(_)
        | ExitParams::Toll { .. }
        | ExitParams::Hidden(_)
        | ExitParams::MapChange { .. }
        | ExitParams::Remote(_) => return Err(Refused::Special),
        _ => {}
    }
    // the move; marked even when it lands back on its saved room and trail
    if let Some(m) = world.active_monsters.by_number_mut(monnum) {
        m.lastdir = dir.code() as i16;
        world.active_monsters.mark_dirty(monnum);
    }
    let mut moved = Err(Refused::Full);
    if take_monster_from_room(world, start, monnum).is_some() {
        if add_monster_to_room(world, to, monnum).is_some() {
            moved = Ok(());
            if !quiet {
                announce(world, &mon.name, start, to, dir, usrnum);
            }
            if let Some(m) = world.active_monsters.by_number_mut(monnum) {
                m.room = to.room;
                m.trail.copy_within(0..NAMTRAIL - 1, 1);
                m.trail[0] = to.room;
            }
            save_room(world, to);
        } else {
            add_monster_to_room(world, start, monnum);
        }
        save_room(world, start);
    }
    moved
}

/// A shut exit's refusal: locked, or only shut.
fn shut(lock: Lock) -> Refused {
    if lock == Lock::Locked {
        Refused::Locked
    } else {
        Refused::Closed
    }
}

/// The departure line for the room left and the arrival line for the room entered, then
/// the noise next door.
pub(crate) fn announce(
    world: &mut World,
    name: &str,
    from: RoomKey,
    to: RoomKey,
    dir: Direction,
    usrnum: Option<SessionId>,
) {
    let mon = name.to_string();
    let left = match dir {
        Direction::Up => Msg::MonsterLeftUp { mon: mon.clone() },
        Direction::Down => Msg::MonsterLeftDown { mon: mon.clone() },
        _ => Msg::MonsterLeftDir {
            mon: mon.clone(),
            dir: dirname(world, dir),
        },
    };
    tell_room_all(world, from, [usrnum, None], left);
    let rev = dir.reverse().unwrap_or(Direction::North);
    let arrive = |world: &World, sic: bool| match rev {
        Direction::Up => Msg::MonsterArrivesAbove { mon: mon.clone() },
        Direction::Down => Msg::MonsterArrivesBelow { mon: mon.clone() },
        _ if sic => Msg::MonsterArrivesDirSic {
            mon: mon.clone(),
            dir: dirname(world, rev),
        },
        _ => Msg::MonsterArrivesDir {
            mon: mon.clone(),
            dir: dirname(world, rev),
        },
    };
    match usrnum {
        Some(u) => {
            // the player who caused it gets the line; the room gets the second
            // copy, which leaves out "room" (sic)
            let m = arrive(world, false);
            tell_user(world, u, m);
            let m = arrive(world, true);
            tell_room_all(world, to, [Some(u), None], m);
        }
        None => {
            let m = arrive(world, false);
            tell_room_all(world, to, [None, None], m);
        }
    }
    display_entry_movement(world, Some(rev), to);
}

/// Members of the leader's group in the room it left, and leaders of the group with a lower
/// level, follow, up to `maxfollow` of them. (sic) The known monster is reused for each
/// follower looked at, so from the first on the limit is that monster's `maxfollow`, not
/// the leader's.
fn take_followers(
    world: &mut World,
    left: RoomKey,
    dir: Direction,
    usrnum: Option<SessionId>,
    leader: &silvermere_types::records::KnownMonster,
) {
    let group = leader.group;
    let level = leader.level;
    let mut maxfollow = leader.maxfollow;
    let mut cnt = 0u8;
    for i in 0..NROOMMONS {
        if cnt >= maxfollow {
            break;
        }
        let Some(n) = world.room_state.get(&left).map(|s| s.monsters[i]) else {
            return;
        };
        if n.0 == 0 {
            continue;
        }
        let Some(m) = world.active_monsters.by_number(n).cloned() else {
            continue;
        };
        if m.grouprole == GroupRole::Follower
            || (m.grouprole == GroupRole::Leader && m.level < level)
        {
            let Some(k) = world.monsters.get(&m.knownnum).cloned() else {
                continue;
            };
            maxfollow = k.maxfollow;
            if k.group == group {
                cnt += 1;
                move_monster(world, m.number, dir, usrnum, true);
            }
        }
    }
}

/// The exit kinds a random move may take.
pub fn walkable(kind: ExitType) -> bool {
    matches!(
        kind,
        ExitType::Normal
            | ExitType::Key
            | ExitType::Action
            | ExitType::Door
            | ExitType::Gate
            | ExitType::BlockGuard
            | ExitType::SpellTrap
    )
}

/// A random direction among the room's exits a random move may take.
pub fn pick_valid_random_direction(world: &mut World, room: RoomKey) -> Option<Direction> {
    let exits = world.room(room)?.exits;
    let usable: [bool; NDIRS] =
        std::array::from_fn(|i| exits[i].target.0 != 0 && walkable(exits[i].kind));
    spawn::random_direction(usable, &mut world.rng).map(|i| Direction::COMPASS[i])
}

/// The way the monster left `room`, from its trail (room numbers only): the exit of `room`
/// that leads to the room after it in the trail.
pub fn dir_monster_travelling_coord(
    world: &World,
    monster: ActiveMonsterId,
    room: RoomKey,
) -> Option<Direction> {
    let mon = world.active_monsters.by_number(monster)?;
    if mon.room == room.room {
        return None;
    }
    for i in 1..NAMTRAIL {
        if mon.trail[i] == room.room
            && let Some(rm) = world.room(room)
        {
            let next: RoomId = mon.trail[i - 1];
            for (j, e) in rm.exits.iter().enumerate() {
                if e.target.0 != 0 && e.target == next {
                    return Some(Direction::COMPASS[j]);
                }
            }
        }
    }
    None
}
