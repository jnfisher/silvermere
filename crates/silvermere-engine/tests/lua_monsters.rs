//! `sm.define.monster`: a monster kind a pack builds from scratch is in the running world,
//! spawns where a room or a script asks, and dies like a stock one, without the database
//! (which doesn't have it) being asked to keep its kill time.

use std::sync::Arc;

use silvermere_engine::combat::kill_monster::check_kill_monster;
use silvermere_engine::event_loop::EngineOutput;
use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_engine::{PersistRequest, World};
use silvermere_script::mlua::{IntoLuaMulti, Value};
use silvermere_script::{IdLock, Tier};
use silvermere_types::enums::{Alignment, MonsterType};
use silvermere_types::ids::{ActiveMonsterId, MonsterNo, RoomKey};

use crate::casting::{ROOM, druid, world};

const THIEF: MonsterNo = MonsterNo(9000);

const PACK: &str = "
    sm.define.monster{
      id = 'orc_thief', name = 'orc thief',
      desc = 'A wiry orc in a patched leather jerkin, its eyes always on your purse.',
      gender = 'he', alignment = 'chaotic evil',
      level = 4, exp = 30, maxhp = 38, energy = 900, ac = 12, dr = 2,
    }
    sm.on('spawn_thief', function(map, room)
      local m = sm.room.spawn(map, room, { monster = sm.id.monster('orc_thief') })
      return m and m.id or false
    end)
";

fn scripted() -> World {
    let mut w = world();
    w.script_setup = Some(Arc::new(ScriptSetup {
        sources: vec![("packs/thieves/thieves.lua".into(), PACK.into())],
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::define_into_world(&mut w).expect("the definitions apply");
    lua::start(&mut w).expect("the pack starts");
    w
}

#[test]
fn a_pack_monster_spawns_and_dies_like_a_stock_one() {
    let mut w = scripted();
    let k = w
        .monsters
        .get(&THIEF)
        .expect("the orc thief is a monster of the world");
    assert_eq!((k.name.as_str(), k.level, k.maxhp), ("orc thief", 4, 38));
    assert!(
        w.monqref.iter().any(|q| q.number == THIEF),
        "in the quick reference"
    );
    assert!(w.script_monsters.contains(&THIEF));

    let id = druid(&mut w, "Ayla", 5);
    w.rooms.get_mut(&RoomKey::new(1, ROOM)).unwrap().maxmonsters = 2;
    let got = lua::fire(&mut w, "spawn_thief", Tier::Action, |_, lua| {
        (1, ROOM).into_lua_multi(lua)
    });
    let Some(Value::Integer(n)) = got.into_iter().next() else {
        panic!("no orc thief spawned")
    };
    let mon = ActiveMonsterId(n as i32);
    let m = w
        .active_monsters
        .peek(mon)
        .expect("an active orc thief")
        .clone();
    assert_eq!(m.knownnum, THIEF);
    assert_eq!((m.name.as_str(), m.hp, m.maxhp), ("orc thief", 38, 38));
    assert_eq!((m.ac, m.dr, m.exp, m.maxenergy), (12, 2, 30, 900));
    assert_eq!(
        (m.alignment, m.montype),
        (Alignment::ChaoticEvil, MonsterType::Lair)
    );
    assert!(w.room_state[&RoomKey::new(1, ROOM)].monsters.contains(&mon));

    w.take_outbox();
    w.active_monsters
        .values_mut()
        .find(|m| m.number == mon)
        .unwrap()
        .hp = 0;
    assert!(check_kill_monster(&mut w, mon, Some(id)));
    assert!(w.active_monsters.peek(mon).is_none(), "the thief is gone");
    let wrote_state = w.take_outbox().into_iter().any(|o| {
        matches!(o, EngineOutput::Persist(PersistRequest::MonsterState { number, .. }) if number == THIEF)
    });
    assert!(
        !wrote_state,
        "a pack monster's kill isn't written to the database"
    );
    lua::stop();
}
