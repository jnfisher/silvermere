//! Moving through exits from scripts (design/lua-movement.md): `sm.room.exits` and
//! `sm.room.tell`; `m:walk`, a monster's walk or push; `p:walk`, a player's walk made at
//! once; and `sm.after_blow`, for a walk a blow's hooks ask for. (`'random'`, `on_done`
//! and `way_back` are the commons pack's, over these.)
//!
//! The world is the casting world with a small yard of new rooms on a map of their own:
//! the courtyard, a stable to the east (and back), a locked door north to a shrine (and
//! back), and a loft up a one-way ladder.

use std::sync::Arc;

use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_engine::{SessionId, World};
use silvermere_script::IdLock;
use silvermere_script::Tier;
use silvermere_script::mlua::{IntoLuaMulti, MultiValue, Value};
use silvermere_types::enums::ExitType;
use silvermere_types::ids::RoomKey;

use crate::casting::{KOBOLD, druid, lines, run, spawn, world};
use silvermere_types::enums::{GroupRole, MonsterType};
use silvermere_types::flags::ActiveMonsterFlags;
use silvermere_types::ids::ActiveMonsterId;

const YARD: &str = "
    local MAP = sm.id.map('yard')
    sm.define.room{ id = 'court', map = MAP, name = 'Courtyard', desc = 'A paved yard.',
      exits = { east = 'stable', north = 'shrine', up = 'loft' } }
    sm.define.room{ id = 'stable', map = MAP, name = 'Stable', desc = 'Straw and horses.',
      exits = { west = 'court' } }
    sm.define.room{ id = 'shrine', map = MAP, name = 'Shrine', desc = 'A quiet shrine.',
      exits = { south = 'court' } }
    sm.define.room{ id = 'loft', map = MAP, name = 'Loft', desc = 'A dusty loft.' }
";

/// The yard's rooms by name.
pub struct Yard {
    pub court: RoomKey,
    pub stable: RoomKey,
    pub shrine: RoomKey,
    pub loft: RoomKey,
}

/// The world with the yard and `source` running; the north door locked.
pub fn yard_world(source: &str) -> (World, Yard) {
    let mut w = world();
    w.script_setup = Some(Arc::new(ScriptSetup {
        sources: vec![
            ("yard.lua".into(), YARD.into()),
            ("test.lua".into(), source.into()),
        ],
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::define_into_world(&mut w).expect("the yard is defined");
    lua::start(&mut w).expect("the scripts start");
    let key = |w: &World, name: &str| {
        *w.rooms
            .iter()
            .find(|(_, r)| r.name == name)
            .map(|(k, _)| k)
            .unwrap()
    };
    let yard = Yard {
        court: key(&w, "Courtyard"),
        stable: key(&w, "Stable"),
        shrine: key(&w, "Shrine"),
        loft: key(&w, "Loft"),
    };
    // the way north is a locked door (par1 2: locked)
    let north = &mut w.rooms.get_mut(&yard.court).unwrap().exits[0];
    north.kind = ExitType::Door;
    north.par1 = 2;
    (w, yard)
}

/// A druid standing in `room`.
pub fn standing(w: &mut World, name: &str, room: RoomKey) -> SessionId {
    let id = druid(w, name, 5);
    silvermere_engine::movement::move_user::set_user_location(w, id, room, false);
    lines(w, id);
    id
}

/// Fires `event` with whole numbers as its arguments.
pub fn call(w: &mut World, event: &str, args: Vec<i64>) -> Vec<Value> {
    lua::fire(w, event, Tier::Action, |_, _| {
        Ok(MultiValue::from_iter(
            args.iter().map(|&n| Value::Integer(n)),
        ))
    })
}

fn strings(v: &[Value]) -> Vec<String> {
    match v.first() {
        Some(Value::Table(t)) => t.sequence_values::<String>().map(|s| s.unwrap()).collect(),
        other => panic!("{other:?}"),
    }
}

const EXITS: &str = "
    sm.on('exits', function(map, room)
      local out = {}
      for _, dir in ipairs(sm.room.directions) do
        local e = sm.room.exits(map, room)[dir]
        if e then
          out[#out + 1] = table.concat({ dir, e.map, e.room, e.kind, tostring(e.open),
            tostring(e.locked) }, ' ')
        end
      end
      return out
    end)
";

#[test]
fn a_rooms_exits_are_read_as_they_are_now() {
    let (mut w, y) = yard_world(EXITS);
    let m = i64::from(y.court.map.0);
    let room = |k: RoomKey| i64::from(k.room.0);
    let out = strings(&call(&mut w, "exits", vec![m, room(y.court)]));
    assert_eq!(
        out,
        vec![
            format!("north {m} {} door false true", room(y.shrine)),
            format!("east {m} {} normal true false", room(y.stable)),
            format!("up {m} {} normal true false", room(y.loft)),
        ]
    );
    // the door opened: it reads open, from the room's live state
    w.rooms.get_mut(&y.court).unwrap().exits[0].par1 = 0;
    let out = strings(&call(&mut w, "exits", vec![m, room(y.court)]));
    assert_eq!(
        out[0],
        format!("north {m} {} door true false", room(y.shrine))
    );
    // a room with none, and a room the world doesn't have
    assert!(strings(&call(&mut w, "exits", vec![m, room(y.loft)])).is_empty());
    assert!(strings(&call(&mut w, "exits", vec![m, 99_999])).is_empty());
    lua::stop();
}

#[test]
fn a_rooms_flags_are_read_by_name() {
    let (mut w, y) = yard_world(
        "sm.on('flags', function(map, room)
           local f, out = sm.room.flags(map, room), {}
           for _, k in ipairs({ 'protected', 'patrol', 'owned', 'specalive', 'cleanup',
                                'entryspell', 'ganghouse' }) do
             if f[k] then out[#out + 1] = k end
             assert(f[k] ~= nil or next(f) == nil, k)
           end
           return out
         end)",
    );
    let m = i64::from(y.court.map.0);
    let court = i64::from(y.court.room.0);
    assert!(strings(&call(&mut w, "flags", vec![m, court])).is_empty());
    w.rooms.get_mut(&y.court).unwrap().flags |= silvermere_types::flags::RoomFlags::PROTECTED
        | silvermere_types::flags::RoomFlags::GANGHOUSE;
    assert_eq!(
        strings(&call(&mut w, "flags", vec![m, court])),
        ["protected", "ganghouse"]
    );
    assert!(strings(&call(&mut w, "flags", vec![m, 99_999])).is_empty());
    lua::stop();
}

#[test]
fn a_line_goes_to_a_room_the_script_isnt_in() {
    let (mut w, y) = yard_world(
        "sm.on('shout', function(map, room, a, b)
           local except = nil
           if a and b then except = { sm.player(a), sm.player(b) }
           elseif a then except = sm.player(a) end
           sm.room.tell(map, room, 'A bell rings out!', 'yellow', { except = except })
         end)
         sm.on('bad', function(map, room)
           return { pcall(function() sm.room.tell(map, room, 'x', 'mauve') end) }
         end)",
    );
    let a = standing(&mut w, "Ayla", y.stable);
    let b = standing(&mut w, "Bran", y.stable);
    let c = standing(&mut w, "Cora", y.court);
    let s = |k: RoomKey| vec![i64::from(k.map.0), i64::from(k.room.0)];
    call(&mut w, "shout", s(y.stable));
    assert_eq!(lines(&mut w, a), vec!["A bell rings out!"]);
    assert_eq!(lines(&mut w, b), vec!["A bell rings out!"]);
    assert!(lines(&mut w, c).is_empty(), "not in the stable");
    call(
        &mut w,
        "shout",
        [s(y.stable), vec![i64::from(a.0)]].concat(),
    );
    assert!(lines(&mut w, a).is_empty());
    assert_eq!(lines(&mut w, b), vec!["A bell rings out!"]);
    call(
        &mut w,
        "shout",
        [s(y.stable), vec![i64::from(a.0), i64::from(b.0)]].concat(),
    );
    assert!(lines(&mut w, a).is_empty() && lines(&mut w, b).is_empty());
    let r = call(&mut w, "bad", s(y.stable));
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    assert!(!t.get::<bool>(1).unwrap(), "an unknown colour is an error");
    lua::stop();
}

// --- m:walk ------------------------------------------------------------------------------

const WALK: &str = "
    sm.on('walk', function(n, dir, forced, quiet)
      -- several directions, space-separated: a list, tried in order
      local d = dir
      if dir:find(' ') then
        d = {}
        for one in dir:gmatch('%S+') do d[#d + 1] = one end
      end
      local ok, why = sm.monster(n):walk(d, { forced = forced == 1, quiet = quiet == 1 })
      return { tostring(ok), tostring(why) }
    end)
    sm.on('bad_walk', function(n)
      return { pcall(function() sm.monster(n):walk('sideways') end),
               pcall(function() sm.monster(n):walk('north', 5) end),
               pcall(function() sm.monster(n):walk('random') end),
               pcall(function() sm.monster(n):walk({ 'north', 5 }) end) }
    end)
";

/// A kobold of the yard's area in `room`.
pub fn kobold_in(w: &mut World, room: RoomKey, n: i32) -> ActiveMonsterId {
    let m = spawn(w, KOBOLD, n);
    let home = RoomKey::new(1, crate::casting::ROOM);
    let slot = w.room_state.get_mut(&home).unwrap();
    *slot.monsters.iter_mut().find(|x| **x == m).unwrap() = ActiveMonsterId(0);
    let group = w.rooms.get(&room).unwrap().mongroup;
    let mon = w.active_monsters.peek_mut(m).unwrap();
    (mon.map, mon.room, mon.genroom) = (room.map, room.room, room.room);
    mon.montype = MonsterType::from_code(group as u16);
    let rs = w.room_state.get_mut(&room).unwrap();
    *rs.monsters.iter_mut().find(|x| x.0 == 0).unwrap() = m;
    m
}

fn where_is(w: &World, m: ActiveMonsterId) -> RoomKey {
    let mon = w.active_monsters.peek(m).unwrap();
    RoomKey {
        map: mon.map,
        room: mon.room,
    }
}

fn walk(
    w: &mut World,
    m: ActiveMonsterId,
    dir: &str,
    forced: bool,
    quiet: bool,
) -> (String, String) {
    let r = lua::fire(w, "walk", Tier::Action, |_, lua| {
        (i64::from(m.0), dir, i64::from(forced), i64::from(quiet)).into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    (t.get(1).unwrap(), t.get(2).unwrap())
}

#[test]
fn a_monster_walks_through_an_exit_with_the_stock_lines() {
    let (mut w, y) = yard_world(WALK);
    let here = standing(&mut w, "Ayla", y.court);
    let there = standing(&mut w, "Bran", y.stable);
    let k = kobold_in(&mut w, y.court, 40);
    assert_eq!(
        walk(&mut w, k, "e", false, false),
        ("true".into(), "east".into())
    );
    assert_eq!(where_is(&w, k), y.stable);
    assert!(
        lines(&mut w, here)
            .iter()
            .any(|l| l.contains("kobold thief")),
        "it left"
    );
    assert!(
        lines(&mut w, there)
            .iter()
            .any(|l| l.contains("kobold thief")),
        "it came"
    );
    // quiet: the script's own lines, none of the stock ones
    assert_eq!(
        walk(&mut w, k, "west", false, true),
        ("true".into(), "west".into())
    );
    assert_eq!(where_is(&w, k), y.court);
    assert!(lines(&mut w, here).is_empty() && lines(&mut w, there).is_empty());
    lua::stop();
}

#[test]
fn a_walk_is_refused_by_the_exit_and_the_room() {
    let (mut w, y) = yard_world(WALK);
    let k = kobold_in(&mut w, y.court, 40);
    assert_eq!(
        walk(&mut w, k, "north", false, false),
        ("false".into(), "locked".into())
    );
    assert_eq!(
        walk(&mut w, k, "north", true, false),
        ("false".into(), "locked".into())
    );
    w.rooms.get_mut(&y.court).unwrap().exits[0].par1 = 1;
    assert_eq!(
        walk(&mut w, k, "north", false, false),
        ("false".into(), "closed".into())
    );
    assert_eq!(
        walk(&mut w, k, "west", false, false),
        ("false".into(), "no_exit".into())
    );
    // the stable is another area's
    w.rooms.get_mut(&y.stable).unwrap().mongroup += 1;
    assert_eq!(
        walk(&mut w, k, "east", true, false),
        ("false".into(), "refused".into())
    );
    assert_eq!(where_is(&w, k), y.court);
    lua::stop();
}

#[test]
fn a_walk_through_a_list_takes_the_first_exit_that_works() {
    let (mut w, y) = yard_world(WALK);
    let k = kobold_in(&mut w, y.court, 40);
    // north is locked: east
    assert_eq!(
        walk(&mut w, k, "north east up", false, false),
        ("true".into(), "east".into())
    );
    assert_eq!(where_is(&w, k), y.stable);
    // the loft has no way out
    let l = kobold_in(&mut w, y.loft, 41);
    assert_eq!(
        walk(&mut w, l, "north south down", true, false),
        ("false".into(), "no_exit".into())
    );
    // none works: the last one's refusal
    let c = kobold_in(&mut w, y.court, 42);
    assert_eq!(
        walk(&mut w, c, "west north", false, false),
        ("false".into(), "locked".into())
    );
    assert_eq!(where_is(&w, c), y.court);
    lua::stop();
}

#[test]
fn a_push_moves_a_monster_down_but_never_a_stationary_one() {
    let (mut w, y) = yard_world(WALK);
    let k = kobold_in(&mut w, y.court, 40);
    {
        let m = w.active_monsters.peek_mut(k).unwrap();
        m.flags.insert(ActiveMonsterFlags::DOWN);
        m.downrounds = 3;
    }
    // its own walk: getting up takes the move
    assert_eq!(
        walk(&mut w, k, "east", false, false),
        ("false".into(), "down".into())
    );
    assert_eq!(w.active_monsters.peek(k).unwrap().downrounds, 2);
    // a push: it goes, and stays down
    assert_eq!(
        walk(&mut w, k, "east", true, false),
        ("true".into(), "east".into())
    );
    assert_eq!(where_is(&w, k), y.stable);
    let m = w.active_monsters.peek(k).unwrap();
    assert!(m.flags.contains(ActiveMonsterFlags::DOWN) && m.downrounds == 2);
    // up again, but stationary
    let m = w.active_monsters.peek_mut(k).unwrap();
    m.flags.remove(ActiveMonsterFlags::DOWN);
    m.grouprole = GroupRole::Stationary;
    assert_eq!(
        walk(&mut w, k, "west", false, false),
        ("false".into(), "stationary".into())
    );
    assert_eq!(
        walk(&mut w, k, "west", true, false),
        ("false".into(), "stationary".into())
    );
    lua::stop();
}

#[test]
fn a_walk_of_a_monster_that_is_gone_or_a_bad_direction() {
    let (mut w, y) = yard_world(WALK);
    let k = kobold_in(&mut w, y.court, 40);
    let r = lua::fire(&mut w, "bad_walk", Tier::Action, |_, lua| {
        i64::from(k.0).into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    assert!(!t.get::<bool>(1).unwrap(), "no such direction");
    assert!(!t.get::<bool>(2).unwrap(), "options are a table");
    assert!(!t.get::<bool>(3).unwrap(), "'random' is commons.walk's");
    assert!(!t.get::<bool>(4).unwrap(), "a list of directions");
    assert_eq!(
        walk(&mut w, ActiveMonsterId(999), "east", false, false),
        ("false".into(), "gone".into())
    );
    lua::stop();
}

// a leader's group follows its walk, not a push, unless the script says
#[test]
fn a_leaders_group_follows_a_walk_and_not_a_push() {
    let (mut w, y) = yard_world(
        "sm.on('lead', function(n, dir, forced, followers)
           local f = nil
           if followers == 1 then f = true elseif followers == 0 then f = false end
           return { tostring(sm.monster(n):walk(dir, { forced = forced == 1, followers = f })) }
         end)",
    );
    w.monsters.get_mut(&KOBOLD).unwrap().maxfollow = 2;
    let lead = |w: &mut World, m: ActiveMonsterId, dir: &str, forced: i64, followers: i64| {
        lua::fire(w, "lead", Tier::Action, |_, lua| {
            (i64::from(m.0), dir, forced, followers).into_lua_multi(lua)
        });
    };
    let leader = kobold_in(&mut w, y.court, 40);
    let member = kobold_in(&mut w, y.court, 41);
    w.active_monsters.peek_mut(leader).unwrap().grouprole = GroupRole::Leader;
    w.active_monsters.peek_mut(member).unwrap().grouprole = GroupRole::Follower;
    lead(&mut w, leader, "east", 0, -1);
    assert_eq!(where_is(&w, member), y.stable, "the group follows a walk");
    lead(&mut w, leader, "west", 1, -1);
    assert_eq!(where_is(&w, leader), y.court);
    assert_eq!(where_is(&w, member), y.stable, "not a push");
    lead(&mut w, leader, "east", 0, 0);
    lead(&mut w, leader, "west", 1, 1);
    assert_eq!(
        where_is(&w, member),
        y.court,
        "a push the script lets them follow"
    );
    lua::stop();
}

// --- p:walk ------------------------------------------------------------------------------

const PWALK: &str = "
    sm.on('pwalk', function(id, dir)
      local ok, why = sm.player(id):walk(dir)
      return { tostring(ok), tostring(why) }
    end)
    sm.on('bad_pwalk', function(id)
      return { pcall(function() sm.player(id):walk('random') end),
               pcall(function() sm.player(id):walk('sideways') end) }
    end)
";

fn pwalk(w: &mut World, id: SessionId, dir: &str) -> (String, String) {
    let r = lua::fire(w, "pwalk", Tier::Action, |_, lua| {
        (i64::from(id.0), dir).into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    (t.get(1).unwrap(), t.get(2).unwrap())
}

fn room_of(w: &World, id: SessionId) -> RoomKey {
    w.session(id).unwrap().room_key().unwrap()
}

#[test]
fn a_player_walks_at_once_and_sees_the_room() {
    let (mut w, y) = yard_world(PWALK);
    let a = standing(&mut w, "Ayla", y.court);
    let b = standing(&mut w, "Bran", y.court);
    assert_eq!(pwalk(&mut w, a, "east"), ("true".into(), "east".into()));
    assert_eq!(room_of(&w, a), y.stable);
    assert!(
        lines(&mut w, a).iter().any(|l| l.contains("Stable")),
        "the new room is shown"
    );
    assert!(
        lines(&mut w, b).iter().any(|l| l.contains("Ayla")),
        "the room saw her go"
    );
    assert_eq!(pwalk(&mut w, a, "w"), ("true".into(), "west".into()));
    assert_eq!(room_of(&w, a), y.court);
    lua::stop();
}

#[test]
fn a_players_walk_is_refused_with_the_stock_line() {
    let (mut w, y) = yard_world(PWALK);
    let a = standing(&mut w, "Ayla", y.court);
    assert_eq!(pwalk(&mut w, a, "north"), ("false".into(), "locked".into()));
    assert_eq!(room_of(&w, a), y.court);
    assert!(!lines(&mut w, a).is_empty(), "told why");
    w.rooms.get_mut(&y.court).unwrap().exits[0].par1 = 1;
    assert_eq!(pwalk(&mut w, a, "north"), ("false".into(), "closed".into()));
    assert_eq!(pwalk(&mut w, a, "west"), ("false".into(), "no_exit".into()));
    w.session_mut(a)
        .unwrap()
        .character
        .as_mut()
        .unwrap()
        .status2 |= silvermere_types::flags::PlayerStatus2::HELD;
    assert_eq!(pwalk(&mut w, a, "east"), ("false".into(), "held".into()));
    assert_eq!(room_of(&w, a), y.court);
    let r = lua::fire(&mut w, "bad_pwalk", Tier::Action, |_, lua| {
        i64::from(a.0).into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    assert!(!t.get::<bool>(1).unwrap() && !t.get::<bool>(2).unwrap());
    lua::stop();
}

#[test]
fn a_leaders_party_follows_and_a_member_who_walks_off_leaves_it() {
    let (mut w, y) = yard_world(PWALK);
    let a = standing(&mut w, "Ayla", y.court);
    let b = standing(&mut w, "Bran", y.court);
    let c = standing(&mut w, "Cora", y.court);
    for f in ["bran", "cora"] {
        run(&mut w, a, &format!("invite {f}"));
    }
    run(&mut w, b, "follow ayla");
    run(&mut w, c, "follow ayla");
    assert_eq!(w.session(b).unwrap().party.leader, Some(a));
    // the leader walks: the party steps after her
    assert_eq!(pwalk(&mut w, a, "east"), ("true".into(), "east".into()));
    assert_eq!(room_of(&w, b), y.stable);
    assert_eq!(room_of(&w, c), y.stable);
    // a member walks off: out of the party, and nobody follows him
    assert_eq!(pwalk(&mut w, b, "west"), ("true".into(), "west".into()));
    assert_eq!(room_of(&w, b), y.court);
    assert_eq!(w.session(b).unwrap().party.leader, None);
    assert_eq!(room_of(&w, c), y.stable);
    assert_eq!(w.session(c).unwrap().party.leader, Some(a));
    lua::stop();
}

// --- sm.after_blow: a walk a blow's hooks ask for -------------------------------------------

// The Sohei's throw, short: the round's first blow on the kobold hurls it out once the
// blow is over. A walk in the blow's hooks themselves is an error.
const THROW: &str = "
    local s = {}
    sm.on('blow', function(a, d, b)
      if s.tier or not d.kind_name then return end
      s.tier = sm.tier()
      s.walk_in_blow = pcall(function() d:walk('east') end)
      sm.after_blow(function()
        s.after = sm.tier()
        local ok, why = d:walk('east', { forced = true, quiet = true })
        s.said = tostring(ok) .. ' ' .. tostring(why)
      end)
    end)
    sm.on('read', function()
      return { s.tier, tostring(s.walk_in_blow), s.after, s.said }
    end)
    sm.on('outside', function()
      return { sm.tier(), (pcall(sm.after_blow, function() end)) }
    end)
";

#[test]
fn a_walk_a_blow_asks_for_is_made_when_the_blow_is_over() {
    let (mut w, y) = yard_world(THROW);
    let a = standing(&mut w, "Ayla", y.court);
    let k = kobold_in(&mut w, y.court, 40);
    if let Some(m) = w.active_monsters.peek_mut(k) {
        (m.hp, m.maxhp) = (30_000, 30_000);
    }
    crate::combat_flow::round(&mut w, a, k);
    let r = lua::fire(&mut w, "read", Tier::Action, |_, lua| {
        ().into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    let got: Vec<String> = (1..=4).map(|i| t.get(i).unwrap()).collect();
    assert_eq!(got, ["blow", "false", "action", "true east"]);
    assert_eq!(where_is(&w, k), y.stable, "thrown out");
    assert_eq!(w.script_after_blow, 0);
    lua::stop();
}

#[test]
fn after_blow_is_only_for_a_blows_hooks() {
    let (mut w, _) = yard_world(THROW);
    let r = lua::fire(&mut w, "outside", Tier::Action, |_, lua| {
        ().into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    assert_eq!(t.get::<String>(1).unwrap(), "action");
    assert!(!t.get::<bool>(2).unwrap(), "after_blow outside a blow");
    lua::stop();
}

#[test]
fn a_walks_on_done_must_be_a_function() {
    let (mut w, y) = yard_world(THROW);
    let k = kobold_in(&mut w, y.court, 40);
    let r = lua::fire(&mut w, "fighter_walk", Tier::Action, |_, lua| {
        i64::from(k.0).into_lua_multi(lua)
    });
    assert!(r.is_empty(), "the hook failed: {r:?}");
    assert_eq!(where_is(&w, k), y.court);
    lua::stop();
}
