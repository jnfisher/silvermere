//! `sm.define.room` exits of every type (issue #80): each type's named settings make the
//! exit record the stock rooms have, and bad settings are refused with the exit named.

use silvermere_script::define::{Definitions, StockNames, WorldRecords, install};
use silvermere_script::{IdLock, Kind, load_sources};
use silvermere_types::enums::ExitType;
use silvermere_types::flags::ExitFlags;
use silvermere_types::ids::{ItemNo, MapId, MessageNo, RoomId, RoomKey};
use silvermere_types::records::{
    AbilityExit, AlignmentExit, CastExit, ClassOrRaceExit, DoorExit, Exit, ExitParams, ItemExit,
    KeyExit, LevelExit, Lock, Room, SpellTrapExit, TimedExit, TrapExit, TrapState,
};

use crate::support::{rng, vm};

/// The rooms the issue's stock exits use, and the records they name.
const ROOMS: [(u32, u32); 11] = [
    (1, 1),
    (1, 1381),
    (1, 1398),
    (1, 1679),
    (1, 1442),
    (1, 1450),
    (9, 724),
    (9, 725),
    (9, 798),
    (2, 1),
    (1, 2),
];

fn stock() -> StockNames {
    let mut s = StockNames::default();
    for (map, room) in ROOMS {
        s.add_room(map, room);
    }
    for m in [8339, 8340, 66, 1748, 1263, 1264, 8319, 8336, 500, 501] {
        s.add(Kind::Message, m, "");
    }
    s.add(Kind::Item, 68, "dagger");
    s.add(Kind::Item, 70, "iron key");
    s.add(Kind::Spell, 129, "blur");
    s.add(Kind::Class, 5, "warrior");
    s
}

fn run(script: &str) -> Result<(Definitions, IdLock), String> {
    let vm = vm();
    let col = install(vm.lua(), IdLock::default(), stock()).unwrap();
    load_sources(
        &vm,
        &[("packs/keep/keep.lua".into(), script.into())],
        &mut rng(),
    )
    .map_err(|e| e.to_string())?;
    col.finish().map_err(|e| e.join("\n"))
}

/// The rooms after `script`.
fn built(script: &str) -> Vec<Room> {
    let (d, _) = run(script).unwrap();
    let mut rooms: Vec<Room> = ROOMS
        .iter()
        .map(|&(m, r)| Room::blank(RoomKey::new(m, r)))
        .collect();
    d.apply(WorldRecords {
        classes: &mut Vec::new(),
        items: &mut Vec::new(),
        shops: &mut Vec::new(),
        spells: &mut Vec::new(),
        text_blocks: &mut Vec::new(),
        messages: &mut Vec::new(),
        rooms: &mut rooms,
        monsters: &mut Vec::new(),
    })
    .unwrap();
    rooms
}

fn exit(rooms: &[Room], map: u32, room: u32, slot: usize) -> Exit {
    rooms
        .iter()
        .find(|r| r.key == RoomKey::new(map, room))
        .unwrap()
        .exits[slot]
}

fn stock_exit(target: u32, kind: ExitType, p: (u32, i16, i32, i32)) -> Exit {
    Exit {
        target: RoomId(target),
        kind,
        par1: p.0,
        par2: p.1,
        par3: p.2,
        par4: p.3,
    }
}

// the issue's table of stock exits: each defined by name gives the stock room's record
#[test]
fn the_stock_exits_are_made_from_named_settings() {
    let rooms = built(
        "sm.define.room{ change = { map = 1, room = 1398 }, exits = {
           south = { to = { map = 1, room = 1679 }, type = 'text', words = 8339, message = 8340 } } }
         sm.define.room{ change = { map = 9, room = 724 }, exits = {
           north = { to = { map = 9, room = 725 }, type = 'hidden', search = true,
                     opened = 66, name = 1748 },
           east = { to = { map = 9, room = 798 }, type = 'door', lock = 'locked',
                    bonus = -250, open_steps = 1 } } }
         sm.define.room{ change = { map = 1, room = 1442 }, exits = {
           down = { to = { map = 1, room = 1450 }, type = 'hidden', blocks = 1, any_order = true,
                    opened = 1263, name = 1264 },
           north = { to = { map = 1, room = 1442 }, type = 'remote', words = 8319, action = 1,
                     exit = 'down', message = 8336 } } }
         sm.define.room{ change = { map = 1, room = 1 }, exits = {
           east = { to = { map = 1, room = 1381 }, type = 'gate', lock = 'locked' } } }",
    );
    // Text: words 8339, message 8340
    assert_eq!(
        exit(&rooms, 1, 1398, 1),
        stock_exit(1679, ExitType::Text, (8339, 0, 8340, 0))
    );
    // Hidden, searched for: flags 2, blocks 0, opened 66, name 1748
    assert_eq!(
        exit(&rooms, 9, 724, 0),
        stock_exit(725, ExitType::Hidden, (2, 0, 66, 1748))
    );
    // Door: locked, bonus -250, open steps 1, no key
    assert_eq!(
        exit(&rooms, 9, 724, 2),
        stock_exit(798, ExitType::Door, (2, -250, 1, 0))
    );
    // Hidden, opened by an action: flags 16 (blocked 1), blocks -1, opened 1263, name 1264
    assert_eq!(
        exit(&rooms, 1, 1442, 9),
        stock_exit(1450, ExitType::Hidden, (16, -1, 1263, 1264))
    );
    // Remote Action: words 8319, code 19 (action 1 on exit 9), message 8336, its own room
    assert_eq!(
        exit(&rooms, 1, 1442, 0),
        stock_exit(1442, ExitType::RemoteAction, (8319, 19, 8336, 0))
    );
    // Gate: locked, bonus 0, open steps 0, no key
    assert_eq!(
        exit(&rooms, 1, 1, 2),
        stock_exit(1381, ExitType::Gate, (2, 0, 0, 0))
    );
}

// every other type: each named setting lands in its parameter
#[test]
fn every_type_takes_its_named_settings() {
    let cases: Vec<(&str, ExitParams)> = vec![
        ("type = 'normal'", ExitParams::Normal),
        ("type = 'spell'", ExitParams::Spell),
        ("type = 'ticket'", ExitParams::Ticket),
        ("type = 'user_count'", ExitParams::UserCount),
        ("type = 'block_guard'", ExitParams::BlockGuard),
        ("type = 'delay'", ExitParams::Delay),
        (
            "type = 'key', key = 70, lock = 'closed', pick_bonus = -20, open_steps = 3",
            ExitParams::Key(KeyExit {
                key: ItemNo(70),
                lock: Lock::Closed,
                pick_bonus: -20,
                open_steps: 3,
            }),
        ),
        (
            "type = 'item', item = 68, refused = 500, message = 501",
            ExitParams::Item(ItemExit {
                item: ItemNo(68),
                refused: MessageNo(500),
                message: MessageNo(501),
            }),
        ),
        ("type = 'toll', gold = 25", ExitParams::Toll { gold: 25 }),
        (
            "type = 'action', message = 500",
            ExitParams::Action {
                message: MessageNo(500),
            },
        ),
        (
            "type = 'trap', damage = 12, state = 'hidden', message = 500, disarm_failed = 501",
            ExitParams::Trap(TrapExit {
                damage: 12,
                state: TrapState::Hidden,
                message: MessageNo(500),
                disarm_failed: MessageNo(501),
            }),
        ),
        (
            "type = 'door', key = 70",
            ExitParams::Door(DoorExit {
                lock: Lock::Open,
                bonus: 0,
                open_steps: 0,
                key: ItemNo(70),
            }),
        ),
        (
            "type = 'class', only = 5",
            ExitParams::Class(ClassOrRaceExit { only: 5, barred: 0 }),
        ),
        (
            "type = 'class', barred = 5",
            ExitParams::Class(ClassOrRaceExit { only: 0, barred: 5 }),
        ),
        (
            "type = 'race', only = 3, barred = 4",
            ExitParams::Race(ClassOrRaceExit { only: 3, barred: 4 }),
        ),
        (
            "type = 'level', min = 5, max = 20",
            ExitParams::Level(LevelExit { min: 5, max: 20 }),
        ),
        (
            "type = 'alignment', min = -200, max = 50",
            ExitParams::Alignment(AlignmentExit {
                min: u32::from(-200i16 as u16),
                max: 50,
            }),
        ),
        (
            "type = 'timed', message = 500, steps = 6, state = 'closed'",
            ExitParams::Timed(TimedExit {
                message: MessageNo(500),
                steps: 6,
                state: Lock::Locked,
            }),
        ),
        (
            "type = 'cast', spell = 129, after = 129, message = 500, look = 501",
            ExitParams::Cast(CastExit {
                spell: 129,
                after: 129,
                message: MessageNo(500),
                look: MessageNo(501),
            }),
        ),
        (
            "type = 'ability', ability = 'stealth', min = 10, max = 90, refused = 500",
            ExitParams::Ability(AbilityExit {
                ability: 27,
                min: 10,
                max: 90,
                refused: MessageNo(500),
            }),
        ),
        (
            "type = 'spell_trap', spell = 129, state = 'armed_throws', disarmed = 500, message = 501",
            ExitParams::SpellTrap(SpellTrapExit {
                spell: 129,
                state: TrapState::ArmedThrows,
                disarmed: MessageNo(500),
                message: MessageNo(501),
            }),
        ),
    ];
    for (settings, want) in cases {
        let rooms = built(&format!(
            "sm.define.room{{ change = {{ map = 1, room = 1 }}, exits = {{
               west = {{ to = {{ map = 1, room = 2 }}, {settings} }} }} }}"
        ));
        let e = exit(&rooms, 1, 1, 3);
        assert_eq!(e.target, RoomId(2), "{settings}");
        assert_eq!(e.params(), want, "{settings}");
    }
}

#[test]
fn a_remote_actions_exit_is_any_direction_and_its_action_the_tens() {
    let rooms = built(
        "sm.define.room{ change = { map = 1, room = 1 }, exits = {
           up = { to = { map = 1, room = 2 }, type = 'remote_action', words = 8319,
                  action = 10, exit = 'northwest', item = 70 } } }",
    );
    let ExitParams::Remote(r) = exit(&rooms, 1, 1, 8).params() else {
        panic!("a remote action");
    };
    assert_eq!((r.action(), r.exit(), r.item), (10, 5, ItemNo(70)));
}

#[test]
fn a_hidden_exit_takes_its_blocks_in_order_unless_told() {
    let rooms = built(
        "sm.define.room{ change = { map = 1, room = 1 }, exits = {
           north = { to = { map = 1, room = 2 }, type = 'hidden', blocks = 3 },
           south = { to = { map = 1, room = 2 }, type = 'hidden', blocks = 10, search = true } } }",
    );
    let ExitParams::Hidden(h) = exit(&rooms, 1, 1, 0).params() else {
        panic!("hidden");
    };
    assert_eq!(
        h.flags,
        ExitFlags::BLOCKED1 | ExitFlags::BLOCKED2 | ExitFlags::BLOCKED3
    );
    assert_eq!(h.blocks, 3);
    let ExitParams::Hidden(h) = exit(&rooms, 1, 1, 1).params() else {
        panic!("hidden");
    };
    assert!(
        h.flags
            .contains(ExitFlags::NEEDSEARCH | ExitFlags::BLOCKED10)
    );
    assert!(!h.flags.contains(ExitFlags::VISBLOCKED));
}

#[test]
fn map_changes_and_plain_exits_still_work() {
    let rooms = built(
        "sm.define.room{ change = { map = 1, room = 1 }, exits = {
           north = { to = { map = 2, room = 1 }, type = 'map_change' },
           south = { map = 2, room = 1 },
           east = { to = { map = 1, room = 2 } },
           west = false } }",
    );
    let change = stock_exit(1, ExitType::MapChange, (2, 0, 0, 0));
    assert_eq!(exit(&rooms, 1, 1, 0), change);
    assert_eq!(exit(&rooms, 1, 1, 1), change);
    assert_eq!(
        exit(&rooms, 1, 1, 2),
        stock_exit(2, ExitType::Normal, (0, 0, 0, 0))
    );
    assert_eq!(exit(&rooms, 1, 1, 3), Exit::NONE);
    assert_eq!(
        exit(&rooms, 1, 1, 0).params(),
        ExitParams::MapChange { map: MapId(2) }
    );
}

#[test]
fn bad_exit_settings_are_refused_with_the_exit_named() {
    let error = |exit: &str| -> String {
        run(&format!(
            "sm.define.room{{ change = {{ map = 1, room = 1 }}, exits = {{ north = {exit} }} }}"
        ))
        .unwrap_err()
    };
    for (exit, why) in [
        (
            "{ to = { map = 1, room = 2 }, type = 'portal' }",
            "room exits.north: no exit type `portal`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'door', colour = 3 }",
            "a door exit takes lock, bonus, open_steps, key, not `colour`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'normal', lock = 'open' }",
            "a normal exit takes no settings, not `lock`",
        ),
        ("{ type = 'door' }", "give `to`, the room it leads to"),
        (
            "{ to = { map = 1, room = 2 }, type = 'text' }",
            "a text exit needs `words`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'remote', words = 8319 }",
            "a remote exit needs `exit`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'remote', words = 8319, exit = 'sideways' }",
            "`exit` is north, south",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'text', words = 9999 }",
            "words = 9999: no such message",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'door', key = 9999 }",
            "key = 9999: no such item",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'door', lock = 'jammed' }",
            "`lock` is open, closed, locked, not `jammed`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'hidden', blocks = 11 }",
            "`blocks` is 0 to 10",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'hidden', any_order = true }",
            "`any_order` is for an exit with `blocks`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'trap', state = 'sprung' }",
            "`state` is armed, disarmed, hidden",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'ability', ability = 'juggling' }",
            "unknown ability `juggling`",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'remote', words = 8319, exit = 'up', action = 11 }",
            "`action` is 0 to 10",
        ),
        (
            "{ to = { map = 2, room = 1 }, type = 'door' }",
            "room 1/1 exits.north: only a plain or map_change exit leads to another map",
        ),
        (
            "{ to = { map = 1, room = 2 }, type = 'map_change' }",
            "room 1/1 exits.north: a map_change exit leads to another map",
        ),
        (
            "{ to = { map = 1, room = 3 }, type = 'door' }",
            "room 1/1 exits.north: there's no room 1/3",
        ),
    ] {
        let e = error(exit);
        assert!(e.contains(why), "{exit}: {e}");
    }
}

// issue #81: a hidden exit's search bonus has no place in the record, so the definitions
// hand it to the engine by room and exit
#[test]
fn a_hidden_exits_search_bonus_is_kept_beside_the_record() {
    let (d, _) = run("sm.define.room{ change = { map = 9, room = 724 }, exits = {
           north = { to = { map = 9, room = 725 }, type = 'hidden', search = true,
                     search_bonus = -30, opened = 66, name = 1748 },
           east = { to = { map = 9, room = 798 }, type = 'hidden', search = true } } }")
    .unwrap();
    let bonuses = d.exit_search_bonuses();
    assert_eq!(
        bonuses.into_iter().collect::<Vec<_>>(),
        [((RoomKey::new(9, 724), 0), -30)]
    );
    // the record is as without it
    let rooms = built(
        "sm.define.room{ change = { map = 9, room = 724 }, exits = {
           north = { to = { map = 9, room = 725 }, type = 'hidden', search = true,
                     search_bonus = -30, opened = 66, name = 1748 } } }",
    );
    assert_eq!(
        exit(&rooms, 9, 724, 0),
        stock_exit(725, ExitType::Hidden, (2, 0, 66, 1748))
    );
}

#[test]
fn a_search_bonus_is_for_hidden_exits_and_within_100() {
    let error = |exit: &str| -> String {
        run(&format!(
            "sm.define.room{{ change = {{ map = 1, room = 1 }}, exits = {{ north = {exit} }} }}"
        ))
        .unwrap_err()
    };
    let e = error("{ to = { map = 1, room = 2 }, type = 'door', search_bonus = 10 }");
    assert!(e.contains("a door exit takes"), "{e}");
    let e = error("{ to = { map = 1, room = 2 }, type = 'hidden', search_bonus = -101 }");
    assert!(e.contains("`search_bonus` is -100 to 100"), "{e}");
}
