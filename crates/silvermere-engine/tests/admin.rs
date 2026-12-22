//! The admin requests the engine answers: `Who` (the data `display_scan_of_users` lists) and
//! `Broadcast` (the sysop `SPEAK`).

use crate::common;

use std::sync::mpsc::channel;

use silvermere_engine::{AdminRequest, Clock, EngineInput, EngineOutput};
use silvermere_types::enums::MessageLevel;

// Players in the realm only, in `listslot` order (first names upper-cased, sorted).
#[test]
fn who_lists_players_in_the_realm_in_listslot_order() {
    let (mut engine, clock, _rx) = common::engine(8);
    let zed = common::enter(&mut engine.world, "zed", 2140, MessageLevel::High);
    let _bob = common::enter(&mut engine.world, "Bob", 2140, MessageLevel::High);
    let _amy = common::enter(&mut engine.world, "amy", 2189, MessageLevel::High);
    // A connected session that is not in the realm (no character) is not listed.
    let _ = engine.world.ids.alloc();
    engine.world.sessions.get_mut(&zed).unwrap().idle_since = clock.now();
    clock.advance(std::time::Duration::from_secs(42));
    let (reply, rx) = channel();
    engine.handle(EngineInput::Admin(AdminRequest::Who { reply }));
    let rows = rx.recv().unwrap();
    let names: Vec<_> = rows.iter().map(|r| r.first_name.as_str()).collect();
    assert_eq!(names, ["amy", "Bob", "zed"]);
    assert_eq!(
        rows.iter().map(|r| r.listslot).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(rows[2].id, zed);
    assert_eq!(rows[2].idle_secs, 42);
}

// Sysop SPEAK: clear-line, the text and `\r`, then every player in the game gets his prompt;
// no colour prefix.
#[test]
fn broadcast_reaches_every_player_with_a_prompt() {
    let (mut engine, _clock, out) = common::engine(8);
    let a = common::enter(&mut engine.world, "Amy", 2140, MessageLevel::High);
    let b = common::enter(&mut engine.world, "Bob", 2189, MessageLevel::Low);
    let _ = engine.world.ids.alloc(); // connected, not in the realm
    let (reply, rx) = channel();
    engine.handle(EngineInput::Admin(AdminRequest::Broadcast {
        text: "Reboot in 5".into(),
        reply,
    }));
    assert_eq!(rx.recv().unwrap(), 2);
    let writes: Vec<_> = common::drain(&out)
        .into_iter()
        .filter_map(|o| match o {
            EngineOutput::Write { id, bytes } => Some((id, bytes)),
            _ => None,
        })
        .collect();
    assert_eq!(writes.len(), 2);
    assert_eq!([writes[0].0, writes[1].0], [a, b]);
    let text = String::from_utf8_lossy(&writes[0].1).into_owned();
    assert!(text.starts_with("\x1b[79D\x1b[K"), "{text:?}");
    assert!(text.contains("Reboot in 5\r\n"), "{text:?}");
    assert!(!text.contains("\x1b[1;"), "no colour prefix: {text:?}");
}

/// A monster in play copied its known monster when it was made, so a reload that edits the
/// known monster (Daydream's live publish: `POST /v1/world-hold/{id}/reload`) brings it up
/// to date: Betram the armourer, renamed and made tougher, takes the new name, armour and
/// hit points; a wounded copy keeps its wounds; a copy with one of the random names keeps
/// it; what the edit left alone (experience play changed) and another known monster's
/// copies stay as they are. Each monster changed is written.
#[test]
fn reload_brings_the_monsters_in_play_up_to_date() {
    use silvermere_engine::world::blank;
    use silvermere_engine::{Engine, PersistRequest, SeededRng, World};
    use silvermere_types::ids::{ActiveMonsterId, MapId, MonsterNo, RoomId};

    const BETRAM: MonsterNo = MonsterNo(1);
    let mut s = common::tiny_snapshot();
    let k = s.monsters.iter_mut().find(|m| m.number == BETRAM).unwrap();
    k.name = "Betram".into();
    k.maxhp = 1000;
    k.energy = 1000;
    k.ac = 5;
    k.exp = 5;
    let copy = |n: i32, known: MonsterNo, name: &str, hp: i16| {
        let mut m = blank::clear_active_monster(ActiveMonsterId(n));
        m.knownnum = known;
        m.name = name.into();
        m.map = MapId(1);
        m.room = RoomId(2140);
        m.genroom = RoomId(2140);
        m.maxhp = 1000;
        m.hp = hp;
        m.maxenergy = 1000;
        m.energy = 1000;
        m.ac = 5;
        m.exp = 7; // play's own: the edit leaves experience alone
        m.target = -1;
        m
    };
    s.active_monsters = vec![
        copy(1, BETRAM, "Betram", 1000),
        copy(2, BETRAM, "Betram", 300),
        copy(3, BETRAM, "Bob", 1000),
        copy(4, MonsterNo(2), "Betram", 1000),
    ];
    let world = World::load(common::test_config(), 4, s.clone(), 0).unwrap();
    let (tx, out) = channel();
    let mut engine = Engine::new(world, common::TestClock::new(), SeededRng::new(1), tx);
    let other_before = engine
        .world
        .active_monsters
        .peek(ActiveMonsterId(4))
        .cloned()
        .unwrap();

    let mut edited = s;
    let k = edited
        .monsters
        .iter_mut()
        .find(|m| m.number == BETRAM)
        .unwrap();
    k.name = "Bertrand".into();
    k.maxhp = 2000;
    k.ac = 9;
    let (reply, rx) = channel();
    engine.handle(EngineInput::Admin(AdminRequest::ReloadContent {
        snapshot: Box::new(edited),
        reply,
    }));
    rx.recv().unwrap().unwrap();

    let w = &engine.world;
    let m = |n: i32| w.active_monsters.peek(ActiveMonsterId(n)).unwrap();
    assert_eq!(w.monsters[&BETRAM].name, "Bertrand");
    assert_eq!(
        (m(1).name.as_str(), m(1).ac, m(1).exp, m(1).maxhp, m(1).hp),
        ("Bertrand", 9, 7, 2000, 2000)
    );
    assert_eq!(
        (m(2).name.as_str(), m(2).maxhp, m(2).hp),
        ("Bertrand", 2000, 300)
    );
    assert_eq!((m(3).name.as_str(), m(3).ac, m(3).hp), ("Bob", 9, 2000));
    // energy was not edited
    assert_eq!((m(1).maxenergy, m(1).energy), (1000, 1000));
    assert_eq!(*m(4), other_before);

    let written: Vec<_> = common::drain(&out)
        .into_iter()
        .filter_map(|o| match o {
            EngineOutput::Persist(PersistRequest::ActiveMonster(m)) => Some(*m),
            _ => None,
        })
        .collect();
    let numbers: Vec<i32> = written.iter().map(|m| m.number.0).collect();
    assert_eq!(numbers, [1, 2, 3], "each monster changed is written, once");
    assert_eq!(written[0], *m(1));
    for n in 1..=4 {
        assert!(!w.active_monsters.is_dirty(ActiveMonsterId(n)));
    }

    // a reload that edits nothing changes and writes nothing
    let unchanged: Vec<_> = (1..=4).map(|n| m(n).clone()).collect();
    let again = engine.world.monsters.values().cloned().collect();
    let mut same = common::tiny_snapshot();
    same.monsters = again;
    let (reply, rx) = channel();
    engine.handle(EngineInput::Admin(AdminRequest::ReloadContent {
        snapshot: Box::new(same),
        reply,
    }));
    rx.recv().unwrap().unwrap();
    let w = &engine.world;
    for (n, was) in (1..=4).zip(unchanged) {
        assert_eq!(*w.active_monsters.peek(ActiveMonsterId(n)).unwrap(), was);
    }
    assert!(
        !common::drain(&out)
            .into_iter()
            .any(|o| matches!(o, EngineOutput::Persist(PersistRequest::ActiveMonster(_))))
    );
}

/// A changed energy per round follows the hit points' rule: a monster at its full energy
/// goes to the new figure, one below it stays (at most the new figure).
#[test]
fn reload_moves_energy_with_its_maximum() {
    use silvermere_engine::World;
    use silvermere_engine::world::blank;
    use silvermere_types::ids::{ActiveMonsterId, MapId, RoomId};

    let mut s = common::tiny_snapshot();
    s.monsters[0].energy = 400;
    let known = s.monsters[0].clone();
    let copy = |n: i32, energy: u16| {
        let mut m = blank::clear_active_monster(ActiveMonsterId(n));
        m.knownnum = known.number;
        m.name = known.name.clone();
        m.map = MapId(1);
        m.room = RoomId(2140);
        m.maxenergy = 400;
        m.energy = energy;
        m.target = -1;
        m
    };
    s.active_monsters = vec![copy(1, 400), copy(2, 350)];
    let mut world = World::load(common::test_config(), 4, s.clone(), 0).unwrap();
    let m = |w: &World, n: i32| {
        let m = w.active_monsters.peek(ActiveMonsterId(n)).unwrap();
        (m.maxenergy, m.energy)
    };
    s.monsters[0].energy = 600;
    world.reload_content(&s).unwrap();
    assert_eq!(m(&world, 1), (600, 600));
    assert_eq!(m(&world, 2), (600, 350));
    s.monsters[0].energy = 300;
    world.reload_content(&s).unwrap();
    assert_eq!(m(&world, 1), (300, 300));
    assert_eq!(m(&world, 2), (300, 300));
}
