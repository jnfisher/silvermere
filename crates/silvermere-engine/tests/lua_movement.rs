//! Moving through exits from scripts (design/lua-movement.md): `sm.room.exits`,
//! `sm.room.way_back` and `sm.room.tell`.
//!
//! The world is the casting world with a small yard of new rooms on a map of their own:
//! the courtyard, a stable to the east (and back), a locked door north to a shrine (and
//! back), and a loft up a one-way ladder.

use std::sync::Arc;

use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_engine::{SessionId, World};
use silvermere_script::IdLock;
use silvermere_script::Tier;
use silvermere_script::mlua::{MultiValue, Value};
use silvermere_types::enums::ExitType;
use silvermere_types::ids::RoomKey;

use crate::casting::{druid, lines, world};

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
    sm.on('back', function(fm, fr, tm, tr)
      return { tostring(sm.room.way_back({ map = fm, room = fr }, { map = tm, room = tr })) }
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
fn the_way_back_is_found_or_is_nil() {
    let (mut w, y) = yard_world(EXITS);
    let k = |k: RoomKey| vec![i64::from(k.map.0), i64::from(k.room.0)];
    let back = |w: &mut World, from: RoomKey, to: RoomKey| {
        strings(&call(w, "back", [k(from), k(to)].concat()))[0].clone()
    };
    assert_eq!(back(&mut w, y.court, y.stable), "west");
    assert_eq!(back(&mut w, y.court, y.shrine), "south");
    // the ladder goes one way
    assert_eq!(back(&mut w, y.court, y.loft), "nil");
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
