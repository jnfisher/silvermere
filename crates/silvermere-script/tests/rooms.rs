//! `sm.define.room`: changes to rooms already in the world.

use silvermere_script::define::{Definitions, StockNames, WorldRecords, install};
use silvermere_script::{IdLock, Kind, load_sources};
use silvermere_types::enums::{ExitType, GangHouse, RoomType};
use silvermere_types::flags::RoomFlags;
use silvermere_types::ids::{
    ActiveMonsterId, ItemNo, MonsterNo, RoomId, RoomKey, ShopNo, TextBlockNo,
};
use silvermere_types::records::{Coins, Exit, Room, RoomItem};

use crate::support::{rng, vm};

const NO_ITEM: RoomItem = RoomItem {
    item: ItemNo(0),
    uses: 0,
    count: 0,
};

/// A stock room: a Newhaven arena, with some of everything set.
fn arena(n: u32) -> Room {
    Room {
        key: RoomKey::new(1, n),
        name: "Newhaven, Arena".into(),
        desc: std::array::from_fn(|i| format!("line {i}")),
        mapfile: "NEWHAVEN".into(),
        exits: std::array::from_fn(|i| Exit {
            target: RoomId(if i == 0 { 2189 } else { 0 }),
            kind: ExitType::from_code(0),
            par1: 0,
            par2: 0,
            par3: 0,
            par4: 0,
        }),
        monsters: [ActiveMonsterId(0); silvermere_types::NROOMMONS],
        room_type: RoomType::Arena,
        shopnum: ShopNo(0),
        owner: String::new(),
        minlevel: 1,
        maxlevel: 3,
        genmonster: MonsterNo(0),
        light: 0,
        ganghouse: GangHouse::None,
        items: [NO_ITEM; silvermere_types::NROOMITEMS],
        hiditems: [NO_ITEM; silvermere_types::NHIDITEMS],
        coins: Coins::default(),
        hidcoins: Coins::default(),
        maxmonsters: 2,
        mongroup: 6,
        lastkill: 0,
        flags: RoomFlags::SPECALIVE | RoomFlags::PATROL,
        foundmask: 0,
        deathroom: RoomId(0),
        huproom: RoomId(0),
        cmdtext: TextBlockNo(0),
        regendelay: 0,
        areamax: 0,
        areacount: 0,
        ctlroom: RoomId(0),
        specmon: MonsterNo(0),
        placed: [ItemNo(0); silvermere_types::NPLACED],
        protmsg: TextBlockNo(0),
        picktrap: 0,
        roomspell: 0,
        searchers: 0,
        nummonsters: 0,
    }
}

fn rooms() -> Vec<Room> {
    vec![arena(2150), arena(2155)]
}

/// The world's names: rooms 2150, 2155 and 2189 on map 1 (2189 isn't in [`rooms`], as if
/// the stock names and the records disagreed), monster 404, shop 5, spell 129, text 9467,
/// item 68.
fn stock() -> StockNames {
    let mut s = StockNames::default();
    for r in [2150, 2155, 2189] {
        s.add_room(1, r);
    }
    s.add_monster(404);
    s.add(Kind::Shop, 5, "Sword Shop");
    s.add(Kind::Spell, 129, "blur");
    s.add(Kind::Text, 9467, "");
    s.add(Kind::Item, 68, "dagger");
    s
}

fn define(script: &str) -> Result<Definitions, String> {
    let vm = vm();
    let col = install(vm.lua(), IdLock::default(), stock()).unwrap();
    load_sources(&vm, &[("t.lua".into(), script.into())], &mut rng()).map_err(|e| e.to_string())?;
    col.finish().map(|(d, _)| d).map_err(|e| e.join("\n"))
}

fn apply(d: &Definitions, rooms: &mut Vec<Room>) -> Result<(), Vec<String>> {
    d.apply(WorldRecords {
        classes: &mut Vec::new(),
        items: &mut Vec::new(),
        shops: &mut Vec::new(),
        spells: &mut Vec::new(),
        text_blocks: &mut Vec::new(),
        messages: &mut Vec::new(),
        rooms,
        monsters: &mut Vec::new(),
    })
}

/// The rooms after `script`'s changes.
fn changed(script: &str) -> Vec<Room> {
    let d = define(script).unwrap();
    let mut r = rooms();
    apply(&d, &mut r).unwrap();
    r
}

fn error(script: &str) -> String {
    define(script).unwrap_err()
}

#[test]
fn a_change_sets_every_field_it_names() {
    let r = changed(
        r#"
sm.define.room{
  change = { map = 1, room = 2150 },
  name = "Newhaven, Old Arena",
  desc = { "Sand.", "More sand." },
  mapfile = "ARENA2",
  room_type = "Normal",
  flags = { "Protected", "entry_spell" },
  light = -2,
  shopnum = 5,
  ganghouse = "Red",
  mongroup = 7, minlevel = 2, maxlevel = 4, maxmonsters = 3,
  genmonster = 404, specmon = 404,
  regendelay = 5, areamax = 6, ctlroom = 2155,
  roomspell = 129, picktrap = 129,
  cmdtext = 9467, protmsg = 9467,
  deathroom = 2189, huproom = 2155,
  placed = { 68, 68 },
}
"#,
    );
    let a = &r[0];
    assert_eq!(a.name, "Newhaven, Old Arena");
    assert_eq!(a.desc[0], "Sand.");
    assert_eq!(a.desc[1], "More sand.");
    // the lines not given are cleared, not left from the old description
    assert_eq!(a.desc[2], "");
    assert_eq!(a.desc[6], "");
    assert_eq!(a.mapfile, "ARENA2");
    assert_eq!(a.room_type, RoomType::Normal);
    // the game's own flags stay; the script's replace the rest
    assert_eq!(
        a.flags,
        RoomFlags::SPECALIVE | RoomFlags::PROTECTED | RoomFlags::ENTRYSPELL
    );
    assert_eq!(a.light, -2);
    assert_eq!(a.shopnum, ShopNo(5));
    assert_eq!(a.ganghouse, GangHouse::Red);
    assert_eq!(
        (a.mongroup, a.minlevel, a.maxlevel, a.maxmonsters),
        (7, 2, 4, 3)
    );
    assert_eq!((a.genmonster, a.specmon), (MonsterNo(404), MonsterNo(404)));
    assert_eq!((a.regendelay, a.areamax, a.ctlroom), (5, 6, RoomId(2155)));
    assert_eq!((a.roomspell, a.picktrap), (129, 129));
    assert_eq!(
        (a.cmdtext, a.protmsg),
        (TextBlockNo(9467), TextBlockNo(9467))
    );
    assert_eq!((a.deathroom, a.huproom), (RoomId(2189), RoomId(2155)));
    assert_eq!(a.placed[..3], [ItemNo(68), ItemNo(68), ItemNo(0)]);
    // the other room is untouched
    assert_eq!(r[1], arena(2155));
}

#[test]
fn a_change_leaves_every_field_it_does_not_name() {
    let r = changed(r#"sm.define.room{ change = { map = 1, room = 2150 }, light = 1 }"#);
    let mut want = arena(2150);
    want.light = 1;
    assert_eq!(r[0], want);
}

#[test]
fn zero_clears_a_reference_and_an_empty_list_clears_flags_and_placed_items() {
    let mut start = rooms();
    start[0].shopnum = ShopNo(5);
    start[0].genmonster = MonsterNo(404);
    start[0].deathroom = RoomId(2155);
    start[0].roomspell = 129;
    start[0].placed[0] = ItemNo(68);
    let d = define(
        r#"sm.define.room{ change = { map = 1, room = 2150 }, shopnum = 0, genmonster = 0,
             deathroom = 0, roomspell = 0, flags = {}, placed = {} }"#,
    )
    .unwrap();
    apply(&d, &mut start).unwrap();
    assert_eq!(start[0].shopnum, ShopNo(0));
    assert_eq!(start[0].genmonster, MonsterNo(0));
    assert_eq!(start[0].deathroom, RoomId(0));
    assert_eq!(start[0].roomspell, 0);
    assert_eq!(start[0].flags, RoomFlags::SPECALIVE);
    assert_eq!(start[0].placed, [ItemNo(0); silvermere_types::NPLACED]);
}

#[test]
fn changes_to_one_room_apply_in_order() {
    let r = changed(
        r#"
sm.define.room{ change = { map = 1, room = 2150 }, light = 1, maxmonsters = 4 }
sm.define.room{ change = { map = 1, room = 2150 }, light = 2 }
"#,
    );
    assert_eq!((r[0].light, r[0].maxmonsters), (2, 4));
}

#[test]
fn a_room_the_records_lack_is_a_problem_when_applied() {
    let d = define(r#"sm.define.room{ change = { map = 1, room = 2189 }, light = 1 }"#).unwrap();
    let problems = apply(&d, &mut rooms()).unwrap_err();
    assert_eq!(problems, vec!["room 1/2189: not in the world".to_string()]);
}

#[test]
fn a_change_names_a_room_of_the_world() {
    assert!(
        error("sm.define.room{ light = 1 }")
            .contains("give `id` and `map` for a new room, or `change = { map = m, room = r }`")
    );
    assert!(
        error("sm.define.room{ change = { map = 1 } }")
            .contains("`change` is { map = m, room = r }")
    );
    assert!(
        error("sm.define.room{ change = { room = 2150 } }")
            .contains("`change` is { map = m, room = r }")
    );
    assert!(
        error("sm.define.room{ change = { map = 1, room = 9 } }")
            .contains("change = { map = 1, room = 9 }: the world has no such room")
    );
    assert!(
        error("sm.define.room{ change = { map = 2, room = 2150 } }")
            .contains("the world has no such room")
    );
    assert!(error("sm.define.room{ id = 'gate' }").contains("`gate`: a new room needs its `map`"));
    assert!(
        error("sm.define.room{ id = 'gate', map = 1, change = { map = 1, room = 2150 } }")
            .contains("give `id` and `map` for a new room")
    );
}

#[test]
fn texts_are_checked() {
    let c = "sm.define.room{ change = { map = 1, room = 2150 }, ";
    assert!(error(&format!("{c} name = '' }}")).contains("a room name is 1-52 characters"));
    assert!(error(&format!("{c} name = '{}' }}", "x".repeat(53))).contains("1-52"));
    define(&format!("{c} name = '{}' }}", "x".repeat(52))).unwrap();
    assert!(
        error(&format!("{c} desc = {{ '{}' }} }}", "x".repeat(71)))
            .contains("a description line is at most 70 characters")
    );
    define(&format!("{c} desc = {{ '{}' }} }}", "x".repeat(70))).unwrap();
    assert!(
        error(&format!(
            "{c} desc = {{ '1','2','3','4','5','6','7','8' }} }}"
        ))
        .contains("`desc` has at most 7 lines")
    );
    assert!(error(&format!("{c} mapfile = 'ABCDEFGHIJKLM' }}")).contains("at most 12 characters"));
    assert!(error(&format!("{c} mapfile = 'A B' }}")).contains("no spaces"));
    define(&format!("{c} mapfile = 'ABCDEFGHIJKL' }}")).unwrap();
}

#[test]
fn names_are_checked() {
    let c = "sm.define.room{ change = { map = 1, room = 2150 }, ";
    assert!(error(&format!("{c} room_type = 'Garden' }}")).contains("unknown room type `Garden`"));
    // the original spelling
    define(&format!("{c} room_type = 'Colliseum' }}")).unwrap();
    assert!(error(&format!("{c} ganghouse = 'Pink' }}")).contains("unknown gang house `Pink`"));
    assert!(
        error(&format!("{c} flags = {{ 'Haunted' }} }}")).contains("unknown room flag `Haunted`")
    );
    // the game's own flags aren't the script's to set
    assert!(error(&format!("{c} flags = {{ 'Owned' }} }}")).contains("unknown room flag `Owned`"));
    assert!(error(&format!("{c} flags = {{ 'SpecAlive' }} }}")).contains("unknown room flag"));
}

#[test]
fn numbers_are_checked() {
    let c = "sm.define.room{ change = { map = 1, room = 2150 }, ";
    for key in ["minlevel", "maxlevel", "regendelay", "areamax"] {
        assert!(
            error(&format!("{c} {key} = -1 }}")).contains(&format!("{key} is 0 or more")),
            "{key}"
        );
        define(&format!("{c} {key} = 0 }}")).unwrap();
    }
    assert!(error(&format!("{c} maxmonsters = 16 }}")).contains("maxmonsters is at most 15"));
    define(&format!("{c} maxmonsters = 15 }}")).unwrap();
    assert!(error(&format!("{c} light = 40000 }}")).contains("`light`"));
}

#[test]
fn references_are_checked() {
    let c = "sm.define.room{ change = { map = 1, room = 2150 }, ";
    assert!(error(&format!("{c} shopnum = 6 }}")).contains("shopnum = 6: no such shop"));
    assert!(error(&format!("{c} roomspell = 130 }}")).contains("roomspell = 130: no such spell"));
    assert!(error(&format!("{c} picktrap = 130 }}")).contains("picktrap = 130: no such spell"));
    assert!(error(&format!("{c} cmdtext = 1 }}")).contains("cmdtext = 1: no such text"));
    assert!(error(&format!("{c} protmsg = 1 }}")).contains("protmsg = 1: no such text"));
    assert!(
        error(&format!("{c} genmonster = 405 }}")).contains("genmonster = 405: no such monster")
    );
    assert!(error(&format!("{c} specmon = 405 }}")).contains("specmon = 405: no such monster"));
    for key in ["ctlroom", "deathroom", "huproom"] {
        assert!(
            error(&format!("{c} {key} = 9 }}"))
                .contains(&format!("{key} = 9: map 1 has no room 9")),
            "{key}"
        );
    }
    assert!(error(&format!("{c} placed = {{ 69 }} }}")).contains("placed item 69: no such item"));
    assert!(
        error(&format!(
            "{c} placed = {{ 68,68,68,68,68,68,68,68,68,68,68 }} }}"
        ))
        .contains("at most 10 placed items")
    );
    define(&format!(
        "{c} placed = {{ 68,68,68,68,68,68,68,68,68,68 }} }}"
    ))
    .unwrap();
}

#[test]
fn a_reference_may_name_a_record_defined_before_it() {
    let d = define(
        r#"
sm.define.spell{ id = "arena_bell", like = 129, name = "arena bell" }
sm.define.room{ change = { map = 1, room = 2150 }, roomspell = sm.id.spell("arena_bell") }
"#,
    )
    .unwrap();
    assert_eq!(
        d.rooms[0].roomspell,
        Some(d.spells[0].target.number() as i16)
    );
}
