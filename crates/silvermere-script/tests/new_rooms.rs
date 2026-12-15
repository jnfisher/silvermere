//! `sm.define.room` with `id`: new rooms on a map of the world or a new one, their numbers
//! kept in the lock, exits by name or by map and room, and a description given as one
//! paragraph.

use silvermere_script::define::{Definitions, StockNames, WorldRecords, install, wrap_desc};
use silvermere_script::{IdLock, Kind, load_sources};
use silvermere_types::enums::{ExitType, RoomType};
use silvermere_types::ids::{RoomId, RoomKey};
use silvermere_types::records::{Exit, Room};

use crate::support::{rng, vm};

/// The world: map 1 with rooms 1-50 (47 is the gate), map 2 with rooms 1-3.
fn stock() -> StockNames {
    let mut s = StockNames::default();
    for r in 1..=50 {
        s.add_room(1, r);
    }
    for r in 1..=3 {
        s.add_room(2, r);
    }
    s
}

fn world_rooms() -> Vec<Room> {
    let mut v: Vec<Room> = (1..=50).map(|r| Room::blank(RoomKey::new(1, r))).collect();
    v.extend((1..=3).map(|r| Room::blank(RoomKey::new(2, r))));
    v
}

fn run(lock: IdLock, script: &str) -> Result<(Definitions, IdLock), String> {
    run_over(stock(), lock, script)
}

fn run_over(
    stock: StockNames,
    lock: IdLock,
    script: &str,
) -> Result<(Definitions, IdLock), String> {
    let vm = vm();
    let col = install(vm.lua(), lock, stock).unwrap();
    load_sources(
        &vm,
        &[("packs/road/road.lua".into(), script.into())],
        &mut rng(),
    )
    .map_err(|e| e.to_string())?;
    col.finish().map_err(|e| e.join("\n"))
}

fn error(script: &str) -> String {
    run(IdLock::default(), script).unwrap_err()
}

/// The world's rooms after `script`, and the lock it leaves.
fn built(lock: IdLock, script: &str) -> (Vec<Room>, IdLock) {
    let (d, lock) = run(lock, script).unwrap();
    let mut rooms = world_rooms();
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
    (rooms, lock)
}

fn room(rooms: &[Room], map: u32, room: u32) -> &Room {
    rooms
        .iter()
        .find(|r| r.key == RoomKey::new(map, room))
        .unwrap_or_else(|| panic!("no room {map}/{room}"))
}

const ROAD: &str = "
    local MAP = sm.id.map('road')
    sm.define.room{ id = 'road_1', map = MAP, name = 'The Old Trade Road',
      desc = 'A rutted road runs west from the city gate.',
      exits = { east = { map = 1, room = 47 }, west = 'road_2' } }
    sm.define.room{ id = 'road_2', map = MAP, name = 'The Old Trade Road',
      exits = { east = 'road_1' } }
    sm.define.room{ change = { map = 1, room = 47 }, name = 'Western Gate',
      exits = { west = 'road_1' } }
";

#[test]
fn a_new_map_takes_the_first_free_number_and_its_rooms_count_from_1() {
    let (rooms, lock) = built(IdLock::default(), ROAD);
    assert_eq!(
        lock.get(Kind::Map, "road:road"),
        Some(18),
        "maps 1-17 are the game's"
    );
    let r1 = room(&rooms, 18, 1);
    assert_eq!(r1.name, "The Old Trade Road");
    assert_eq!(r1.room_type, RoomType::Normal);
    assert_eq!(r1.desc[0], "A rutted road runs west from the city gate.");
    assert_eq!(room(&rooms, 18, 2).name, "The Old Trade Road");
    assert_eq!(rooms.len(), 53 + 2);
    // the lock keeps both rooms as map/room
    let text = lock.to_text();
    assert!(text.contains("room road:road_1 = 18/1"), "{text}");
    assert!(text.contains("room road:road_2 = 18/2"), "{text}");
    assert!(text.contains("map road:road = 18"), "{text}");
    assert_eq!(IdLock::parse(&text).unwrap(), {
        let mut l = IdLock::parse(&text).unwrap();
        l.assign_room("road:road_1", 18, 1).unwrap();
        l
    });
}

#[test]
fn exits_lead_by_name_or_by_map_and_room_and_across_maps() {
    let (rooms, _) = built(IdLock::default(), ROAD);
    let west = |r: &Room| r.exits[3];
    let east = |r: &Room| r.exits[2];
    // the same map: a plain exit
    assert_eq!(
        west(room(&rooms, 18, 1)),
        Exit {
            target: RoomId(2),
            ..Exit::NONE
        }
    );
    assert_eq!(east(room(&rooms, 18, 2)).target, RoomId(1));
    // another map: a Map Change exit to the room
    let back = east(room(&rooms, 18, 1));
    assert_eq!(
        (back.kind, back.target, back.par1),
        (ExitType::MapChange, RoomId(47), 1)
    );
    let out = west(room(&rooms, 1, 47));
    assert_eq!(
        (out.kind, out.target, out.par1),
        (ExitType::MapChange, RoomId(1), 18)
    );
    assert_eq!(room(&rooms, 1, 47).name, "Western Gate");
}

#[test]
fn false_clears_an_exit_and_directions_have_short_names() {
    let (rooms, _) = built(
        IdLock::default(),
        "sm.define.room{ change = { map = 1, room = 1 }, exits = { n = { map = 1, room = 2 },
           nw = { map = 2, room = 3 }, d = { map = 1, room = 4 } } }
         sm.define.room{ change = { map = 1, room = 1 }, exits = { north = false } }",
    );
    let r = room(&rooms, 1, 1);
    assert_eq!(r.exits[0], Exit::NONE, "cleared by the second change");
    // a new room by its map and number
    let (rooms, _) = built(
        IdLock::default(),
        "sm.define.room{ id = 'r', map = sm.id.map('road') }
         sm.define.room{ change = { map = 1, room = 1 }, exits = { w = { map = 18, room = 1 } } }",
    );
    assert_eq!(room(&rooms, 1, 1).exits[3].par1, 18);
    assert_eq!((r.exits[5].kind, r.exits[5].par1), (ExitType::MapChange, 2));
    assert_eq!(r.exits[9].target, RoomId(4));
}

#[test]
fn numbers_kept_in_the_lock_stay_and_new_rooms_go_after_them() {
    let (_, lock) = built(IdLock::default(), ROAD);
    // another start: the same numbers; a room added later goes after them
    let (rooms, lock) = built(
        lock,
        &format!(
            "sm.define.room{{ id = 'road_0', map = sm.id.map('road'), name = 'Ditch' }}\n{ROAD}"
        ),
    );
    assert_eq!(room(&rooms, 18, 3).name, "Ditch");
    assert_eq!(room(&rooms, 18, 1).name, "The Old Trade Road");
    assert_eq!(lock.get(Kind::Map, "road:road"), Some(18));
    // a new room on an existing map goes after its highest
    let (rooms, _) = built(
        IdLock::default(),
        "sm.define.room{ id = 'alley', map = 1, name = 'Alley' }",
    );
    assert_eq!(room(&rooms, 1, 51).name, "Alley");
}

#[test]
fn the_next_free_numbers_can_be_read() {
    let (d, _) = run(
        IdLock::default(),
        "sm.define.text{ id = 'nums', text = sm.map.next() .. ' ' .. sm.map.next_room(1) .. ' '
           .. sm.map.next_room(2) .. ' ' .. sm.map.next_room(99) .. ' '
           .. tostring(sm.map.exists(2)) .. ' ' .. tostring(sm.map.exists(18)) }",
    )
    .unwrap();
    assert_eq!(d.texts[0].text, "18 51 4 1 true false");
    // reading takes nothing: a map named afterwards still gets 18
    let (_, lock) = run(
        IdLock::default(),
        "local n = sm.map.next() local m = sm.id.map('road')
         assert(n == m, n .. ' ~= ' .. m)
         assert(sm.map.next() == 19)
         assert(sm.map.next_room(m) == 1)
         sm.define.room{ id = 'r', map = m }
         assert(sm.map.next_room(m) == 2)",
    )
    .unwrap();
    assert_eq!(lock.get(Kind::Map, "road:road"), Some(18));
}

#[test]
fn a_description_paragraph_is_wrapped_to_the_room_lines() {
    let text = "Before you stands the Western Gates of Silvermere. Smaller than the Main gates \
                across the city, they stand over ten feet high, and are made of three foot \
                thick, steel-banded hardwood. A guard tower stands north of the gate, manned \
                by a lone sentry. Westwall St. continues to the north and south, while Crown \
                street angles off to the east.";
    let lines = wrap_desc(text).unwrap();
    assert!(lines.len() <= 7);
    assert!(lines.iter().all(|l| l.len() <= 70), "{lines:?}");
    assert_eq!(
        lines.join(" "),
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    );
    assert!(
        lines[0].starts_with("Before you stands"),
        "no indent: the game adds it"
    );
    assert!(
        wrap_desc(&"word ".repeat(200))
            .unwrap_err()
            .contains("a room has 7")
    );
    assert!(
        wrap_desc(&"x".repeat(71))
            .unwrap_err()
            .contains("longer than a line")
    );
    // a list of lines is kept as it is
    let (rooms, _) = built(
        IdLock::default(),
        "sm.define.room{ change = { map = 1, room = 1 }, desc = { 'one', 'two' } }",
    );
    assert_eq!(room(&rooms, 1, 1).desc[..3], ["one", "two", ""]);
}

#[test]
fn new_rooms_and_exits_are_checked() {
    assert!(error("sm.define.room{ id = 'r', map = 0 }").contains("map 0 isn't a map"));
    assert!(
        error("sm.define.room{ id = 'r', map = 1 } sm.define.room{ id = 'r', map = 1 }")
            .contains("`r` is defined twice")
    );
    assert!(
        error("sm.define.room{ id = 'r', map = 1, exits = { sideways = 'r' } }")
            .contains("`exits` takes the directions (north, south")
    );
    assert!(
        error("sm.define.room{ id = 'r', map = 1, exits = { west = 'nowhere' } }")
            .contains("exits.west: no script defines a room `road:nowhere`")
    );
    assert!(
        error("sm.define.room{ id = 'r', map = 1, exits = { west = { map = 1, room = 999 } } }")
            .contains("exits.west: there's no room 1/999")
    );
    assert!(
        error("sm.define.room{ id = 'r', map = 1, exits = { west = { map = 1 } } }")
            .contains("exits.west: give { map = m, room = r }")
    );
    assert!(
        error("sm.define.room{ id = 'r', map = 1, exits = { west = 5 } }")
            .contains("exits.west is a room's name, { map = m, room = r }, or false")
    );
    assert!(
        error("sm.define.room{ id = 'r', map = 1, exits = { w = 'r', west = 'r' } }")
            .contains("exits.west is given twice")
    );
    // a room the lock puts on another map
    let mut lock = IdLock::default();
    lock.assign_room("road:r", 2, 4).unwrap();
    assert!(
        run(lock, "sm.define.room{ id = 'r', map = 1 }")
            .unwrap_err()
            .contains("is on map 1 here, but ids.lock has it on map 2 (room 2/4)")
    );
    // a room is named on its map
    assert!(error("sm.id.room('r')").contains("bad argument"));
}

#[test]
fn the_lock_file_reads_rooms_as_map_and_room() {
    let lock = IdLock::parse("room road:gate = 18/1\nmap road:road = 18\n").unwrap();
    assert_eq!(lock.get(Kind::Map, "road:road"), Some(18));
    assert_eq!(
        lock.get(Kind::Room, "road:gate"),
        Some(silvermere_script::ids::room_number(18, 1))
    );
    for bad in [
        "room a = 18",
        "room a = 18/0",
        "room a = x/1",
        "room a = 18/1000000",
    ] {
        assert!(
            IdLock::parse(bad)
                .unwrap_err()
                .to_string()
                .contains("a room is `map/room`"),
            "{bad}"
        );
    }
    assert!(
        IdLock::parse("room a = 18/1\nroom b = 18/1")
            .unwrap_err()
            .to_string()
            .contains("18000001 is already `a`")
    );
}

#[test]
fn a_kept_room_number_the_world_has_is_refused_until_the_scripts_are_in_it() {
    let mut lock = IdLock::default();
    lock.assign_room("road:r", 1, 40).unwrap();
    let script = "sm.define.room{ id = 'r', map = 1 }";
    assert!(
        run(lock.clone(), script)
            .unwrap_err()
            .contains("`r`: ids.lock gives it room 1/40, which the world has")
    );
    // the run for play: the world has the scripts' own rooms
    let mut applied = stock();
    applied.applied = true;
    assert!(run_over(applied, lock, script).is_ok());
}

/// The loop in the modules book's Old Trade Road tutorial (section 7).
#[test]
fn a_run_of_rooms_from_a_list_of_steps_links_both_ways() {
    let (rooms, _) = built(
        IdLock::default(),
        "local M = { MAP = sm.id.map('road') }
         local BACK = { north = 'south', south = 'north', east = 'west', west = 'east',
                        northeast = 'southwest', southwest = 'northeast',
                        northwest = 'southeast', southeast = 'northwest' }
         local ROAD_DESC = 'The old trade road winds on between the fields...'
         sm.define.room{ id = 'trade_road_1', map = M.MAP, exits = { west = 'trade_road_2' } }
         local steps = { 'west', 'west', 'west', 'northwest', 'north' }
         for i, dir in ipairs(steps) do
           local exits = { [BACK[dir]] = 'trade_road_' .. i }
           if steps[i + 1] then
             exits[steps[i + 1]] = 'trade_road_' .. (i + 2)
           end
           sm.define.room{ id = 'trade_road_' .. (i + 1), map = M.MAP,
                           name = 'The Old Trade Road', desc = ROAD_DESC, exits = exits }
         end",
    );
    // 1 -w-> 2 -w-> 3 -w-> 4 -nw-> 5 -n-> 6, and back
    let way = |from: u32, slot: usize| room(&rooms, 18, from).exits[slot].target.0;
    let (n, s, e, w, nw, se) = (0, 1, 2, 3, 5, 6);
    assert_eq!(
        [way(1, w), way(2, w), way(3, w), way(4, nw), way(5, n)],
        [2, 3, 4, 5, 6]
    );
    assert_eq!(
        [way(2, e), way(3, e), way(4, e), way(5, se), way(6, s)],
        [1, 2, 3, 4, 5]
    );
    assert_eq!(
        room(&rooms, 18, 6).exits[n].target.0,
        0,
        "the end of the run"
    );
}
