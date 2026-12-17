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

use crate::casting::{ROOM, druid, lines, world};

const THIEF: MonsterNo = MonsterNo(9000);

const PACK: &str = "
    sm.define.monster{
      id = 'orc_thief', name = 'orc thief',
      desc = 'A wiry orc in a patched leather jerkin, its eyes always on your purse.',
      gender = 'he', alignment = 'chaotic evil',
      level = 4, exp = 30, maxhp = 38, energy = 900, ac = 12, dr = 2,
      attacks = { { pct = 100, accuracy = 200, min = 4, max = 4, energy = 300,
                    hitmsg = sm.id.message('stab') } },
      items = { { item = 1, pct = 100, uses = 2 } },
      cash = { silver = 20 },
    }
    sm.define.message{ id = 'stab',
      texts = { '%s stabs you for %d damage!', '%s stabs %s for %s damage!', '' } }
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

#[test]
fn a_pack_monster_attacks_with_its_own_attack_and_words() {
    use silvermere_engine::combat::attack_monster_user;

    let mut w = scripted();
    let id = druid(&mut w, "Ayla", 5);
    w.rooms.get_mut(&RoomKey::new(1, ROOM)).unwrap().maxmonsters = 2;
    let got = lua::fire(&mut w, "spawn_thief", Tier::Action, |_, lua| {
        (1, ROOM).into_lua_multi(lua)
    });
    let Some(Value::Integer(n)) = got.into_iter().next() else {
        panic!("no orc thief spawned")
    };
    let mon = ActiveMonsterId(n as i32);
    lines(&mut w, id);
    // accuracy 200 hits nearly always; a few rounds make sure of one
    let mut seen = Vec::new();
    for _ in 0..10 {
        if let Some(m) = w.active_monsters.values_mut().find(|m| m.number == mon) {
            m.energy = m.maxenergy as u16;
        }
        attack_monster_user(&mut w, mon, id);
        seen.extend(lines(&mut w, id));
        if seen
            .iter()
            .any(|l| *l == "Orc thief stabs you for 4 damage!")
        {
            break;
        }
    }
    assert!(
        seen.iter()
            .any(|l| *l == "Orc thief stabs you for 4 damage!"),
        "{seen:?}"
    );
    lua::stop();
}

#[test]
fn a_pack_monster_carries_and_drops_what_it_was_given() {
    use silvermere_types::ids::ItemNo;

    let mut w = scripted();
    let id = druid(&mut w, "Ayla", 5);
    let key = RoomKey::new(1, ROOM);
    w.rooms.get_mut(&key).unwrap().maxmonsters = 2;
    let got = lua::fire(&mut w, "spawn_thief", Tier::Action, |_, lua| {
        (1, ROOM).into_lua_multi(lua)
    });
    let Some(Value::Integer(n)) = got.into_iter().next() else {
        panic!("no orc thief spawned")
    };
    let mon = ActiveMonsterId(n as i32);
    let m = w.active_monsters.peek(mon).unwrap().clone();
    assert_eq!(m.items[0], (ItemNo(1), 2), "the long dagger, at 100%");
    assert!(m.cash.silver <= 20 && m.cash.gold == 0, "{:?}", m.cash);
    let silver_before = w.room_state[&key].coins.silver;

    w.active_monsters
        .values_mut()
        .find(|m| m.number == mon)
        .unwrap()
        .hp = 0;
    assert!(check_kill_monster(&mut w, mon, Some(id)));
    let st = &w.room_state[&key];
    assert!(
        st.items.iter().any(|i| i.item == ItemNo(1)),
        "the dagger is on the floor"
    );
    assert_eq!(st.coins.silver, silver_before + m.cash.silver);
    lua::stop();
}

#[test]
fn a_pack_monster_arrives_and_dies_in_its_own_words_and_names() {
    let mut w = world();
    w.script_setup = Some(Arc::new(ScriptSetup {
        sources: vec![(
            "packs/thieves/thieves.lua".into(),
            "sm.define.monster{ id = 'orc_thief', name = 'orc thief', level = 4, maxhp = 38,
               arrivemsg = sm.id.message('thief_arrives'), deathmsg = sm.id.message('thief_dies'),
               namelist = sm.id.text('thief_names') }
             sm.define.message{ id = 'thief_arrives', texts = { '%s slinks in from %s.', '', '' } }
             sm.define.message{ id = 'thief_dies', texts = { '', '', 'The thief crumples, purse and all.' } }
             sm.define.text{ id = 'thief_names', text = 'B:sly' }
             sm.on('spawn_thief', function(map, room)
               local m = sm.room.spawn(map, room, { monster = sm.id.monster('orc_thief') })
               return m and m.id or false
             end)"
                .into(),
        )],
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::define_into_world(&mut w).expect("the definitions apply");
    lua::start(&mut w).expect("the pack starts");
    let id = druid(&mut w, "Ayla", 5);
    w.rooms.get_mut(&RoomKey::new(1, ROOM)).unwrap().maxmonsters = 2;
    lines(&mut w, id);
    let got = lua::fire(&mut w, "spawn_thief", Tier::Action, |_, lua| {
        (1, ROOM).into_lua_multi(lua)
    });
    let Some(Value::Integer(n)) = got.into_iter().next() else {
        panic!("no orc thief spawned")
    };
    let mon = ActiveMonsterId(n as i32);
    assert_eq!(w.active_monsters.peek(mon).unwrap().name, "sly orc thief");
    let seen = lines(&mut w, id);
    assert!(
        seen.iter()
            .any(|l| l == "sly orc thief slinks in from nowhere."),
        "{seen:?}"
    );
    w.active_monsters
        .values_mut()
        .find(|m| m.number == mon)
        .unwrap()
        .hp = 0;
    assert!(check_kill_monster(&mut w, mon, Some(id)));
    let seen = lines(&mut w, id);
    assert!(
        seen.iter()
            .any(|l| l == "The thief crumples, purse and all."),
        "{seen:?}"
    );
    lua::stop();
}

/// The orc thief of phase 6, whole: a player fights it, it fights back with its own attack,
/// and it dies, dropping its loot and giving its experience (`exp` x `level`).
#[test]
fn a_player_kills_the_orc_thief_and_takes_its_experience_and_loot() {
    use silvermere_engine::combat::{Mode, attack_user_monster};
    use silvermere_rules::combat::Move;
    use silvermere_types::ids::ItemNo;

    let mut w = scripted();
    // a short dagger that cuts through the thief's armour
    let dagger = w.items.get_mut(&ItemNo(2)).unwrap();
    dagger.item_type = silvermere_types::enums::ItemType::Weapon;
    dagger.mindmg = 10;
    dagger.maxdmg = 12;
    dagger.speed = 1000;
    let id = druid(&mut w, "Ayla", 5);
    w.session_mut(id)
        .unwrap()
        .character
        .as_mut()
        .unwrap()
        .weapon = ItemNo(2);
    let key = RoomKey::new(1, ROOM);
    w.rooms.get_mut(&key).unwrap().maxmonsters = 2;
    let got = lua::fire(&mut w, "spawn_thief", Tier::Action, |_, lua| {
        (1, ROOM).into_lua_multi(lua)
    });
    let Some(Value::Integer(n)) = got.into_iter().next() else {
        panic!("no orc thief spawned")
    };
    let mon = ActiveMonsterId(n as i32);
    // a few hit points left, so the fight is short
    w.active_monsters
        .values_mut()
        .find(|m| m.number == mon)
        .unwrap()
        .hp = 3;
    let exp_before = w.session(id).unwrap().player().unwrap().exp;
    lines(&mut w, id);
    let mut seen = Vec::new();
    for _ in 0..40 {
        if w.active_monsters.peek(mon).is_none() {
            break;
        }
        w.session_mut(id)
            .unwrap()
            .character
            .as_mut()
            .unwrap()
            .energy = 1000;
        attack_user_monster(&mut w, id, mon, Move::Attack, Move::Attack, Mode::Auto);
        seen.extend(lines(&mut w, id));
    }
    assert!(
        w.active_monsters.peek(mon).is_none(),
        "the thief died: {seen:?}"
    );
    assert!(
        seen.iter().any(|l| l == "You gain 120 experience."),
        "{seen:?}"
    );
    assert_eq!(
        w.session(id).unwrap().player().unwrap().exp,
        exp_before + 120
    );
    assert!(
        w.room_state[&key].items.iter().any(|i| i.item == ItemNo(1)),
        "its dagger is on the floor"
    );
    lua::stop();
}

// issue #81: a hidden exit's search bonus reaches the world beside the room's record
#[test]
fn a_defined_hidden_exits_search_bonus_reaches_the_world() {
    let mut w = world();
    let pack = format!(
        "sm.define.room{{ change = {{ map = 1, room = {ROOM} }}, exits = {{
           up = {{ to = {{ map = 1, room = {ROOM} }}, type = 'hidden', search = true,
                   search_bonus = -40 }} }} }}"
    );
    w.script_setup = Some(Arc::new(ScriptSetup {
        sources: vec![("packs/attic/attic.lua".into(), pack)],
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::define_into_world(&mut w).expect("the definitions apply");
    assert_eq!(
        w.exit_search_bonus.into_iter().collect::<Vec<_>>(),
        [((RoomKey::new(1, ROOM), 8), -40)]
    );
}
