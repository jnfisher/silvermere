//! Definitions: the records scripts add to the world, or change in it, at start.
//!
//! While the scripts load, `sm.define.class`, `.item`, `.shop`, `.spell`, `.monster`, `.text`,
//! `.message`, `.help` and `.room` collect what each script asks for; `sm.id.<kind>(name)` gives the number of a
//! named record (from `ids.lock`, or a new one) and `sm.stock.<kind>(name)` the number of a
//! stock record by its name in the imported world. Nothing touches the world during the
//! load: [`Definitions::apply`] builds the records afterwards, onto the records the world was
//! read with, so a re-import can't lose them and nothing is written to the database.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use mlua::{Lua, Table, Value};
use silvermere_types::enums::{
    Ability, Alignment, ArmourType, Currency, ExitType, GangHouse, Gender, GroupRole, Magery,
    MonsterAttackType, MonsterType, RoomType, WeaponClass, WeaponType,
};
use silvermere_types::flags::{ExitFlags, RoomFlags};
use silvermere_types::ids::{
    ClassNo, ItemNo, MessageNo, MonsterNo, RoomId, RoomKey, ShopNo, SpellNo, TextBlockNo,
};
use silvermere_types::records::{
    AbilityExit, AlignmentExit, CastExit, Class, ClassOrRaceExit, Coins, DoorExit, Exit,
    ExitParams, HiddenExit, Item, ItemExit, KeyExit, KnownMonster, LevelExit, Lock, Message,
    MonsterAttack, MonsterItem, MonsterSpell, RemoteExit, Room, Shop, ShopSlot, Spell,
    SpellTrapExit, TextBlock, TextExit, TimedExit, TrapExit, TrapState,
};

use crate::ids::{IdError, IdLock, Kind, scoped};

/// Levels a class's titles block covers, one line each.
pub const TITLE_LEVELS: u16 = 110;
/// Bytes in one text block part.
const TEXT_PART: usize = 1999;

/// Stock record names by kind, read from the world before the scripts load.
#[derive(Debug, Clone, Default)]
pub struct StockNames {
    names: HashMap<Kind, HashMap<String, Vec<i64>>>,
    numbers: HashMap<Kind, HashSet<i64>>,
    /// The world's rooms, by map and room number.
    rooms: HashSet<(u32, u32)>,
    /// Each map of the world's highest room number.
    highest: HashMap<u32, u32>,
    /// The world already has the scripts' records: the scripts run again after their
    /// definitions went in (the engine's start), so a new room is found in the world.
    pub applied: bool,
}

impl StockNames {
    /// Records a stock record's number and name.
    pub fn add(&mut self, kind: Kind, number: i64, name: &str) {
        self.numbers.entry(kind).or_default().insert(number);
        if !name.trim().is_empty() {
            self.names
                .entry(kind)
                .or_default()
                .entry(name.trim().to_ascii_lowercase())
                .or_default()
                .push(number);
        }
    }

    /// Records a room of the world.
    pub fn add_room(&mut self, map: u32, room: u32) {
        self.rooms.insert((map, room));
        let h = self.highest.entry(map).or_default();
        *h = (*h).max(room);
    }

    /// Whether the world has a room on map `map`.
    pub fn has_map(&self, map: u32) -> bool {
        self.highest.contains_key(&map)
    }

    /// The first room number after the world's rooms on map `map` (1 on a new map).
    pub fn first_free_room(&self, map: u32) -> u32 {
        self.highest.get(&map).map_or(1, |h| h + 1)
    }

    /// Whether the world has room `room` on map `map`.
    pub fn has_room(&self, map: u32, room: u32) -> bool {
        self.rooms.contains(&(map, room))
    }

    /// Records a monster of the world, without its name.
    pub fn add_monster(&mut self, number: i64) {
        self.add(Kind::Monster, number, "");
    }

    /// Whether the world has monster `n`.
    pub fn has_monster(&self, n: i64) -> bool {
        self.has(Kind::Monster, n)
    }

    /// Whether the world has a record of `kind` numbered `n`.
    pub fn has(&self, kind: Kind, n: i64) -> bool {
        match kind {
            Kind::Map => u32::try_from(n).is_ok_and(|m| self.has_map(m)),
            _ => self.numbers.get(&kind).is_some_and(|s| s.contains(&n)),
        }
    }

    /// The one stock record of `kind` called `name` (any case).
    pub fn lookup(&self, kind: Kind, name: &str) -> Result<i64, String> {
        if self.numbers.get(&kind).is_none_or(HashSet::is_empty) {
            return Err(format!(
                "no {kind}s to look `{name}` up in: is a world imported?"
            ));
        }
        match self
            .names
            .get(&kind)
            .and_then(|m| m.get(&name.trim().to_ascii_lowercase()))
            .map(Vec::as_slice)
        {
            Some([n]) => Ok(*n),
            Some(many) => Err(format!(
                "{} stock {kind}s are called `{name}` ({}); use the number",
                many.len(),
                many.iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            None => Err(format!("no stock {kind} is called `{name}`")),
        }
    }
}

/// A new record, or a change to one already in the world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    New(i64),
    Change(i64),
}

impl Target {
    pub fn number(&self) -> i64 {
        match self {
            Target::New(n) | Target::Change(n) => *n,
        }
    }
}

/// `sm.define.class`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassDef {
    pub target: Target,
    pub name: Option<String>,
    pub hp: Option<(i16, i16)>,
    pub exp: Option<i16>,
    pub magic: Option<(Magery, i16)>,
    pub fighting: Option<i16>,
    pub weapons: Option<WeaponClass>,
    pub armour: Option<ArmourType>,
    pub abilities: Vec<(Ability, i16)>,
    /// The titles block's number and its text.
    pub titles: Option<(i64, String)>,
}

/// `sm.define.item`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDef {
    pub target: Target,
    pub like: Option<i64>,
    pub name: Option<String>,
    pub desc: Option<Vec<String>>,
    pub cost: Option<u16>,
    /// The currency `cost` is in.
    pub currency: Option<Currency>,
    pub weapon_type: Option<WeaponType>,
    pub mindmg: Option<i16>,
    pub maxdmg: Option<i16>,
    pub speed: Option<i16>,
    pub accuracy: Option<i16>,
    pub strreq: Option<i16>,
    pub weight: Option<i16>,
    pub limit: Option<u16>,
    pub ac: Option<i16>,
    pub dr: Option<i16>,
    pub classes: Option<Vec<i64>>,
    pub abilities: Vec<(Ability, i16)>,
}

/// `sm.define.shop`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopDef {
    pub target: Target,
    pub like: Option<i64>,
    pub name: Option<String>,
    pub items: Vec<i64>,
}

/// `sm.define.spell`: a new spell copied from one in the world (`like`), or a change to
/// one. `abilities`, when given, replaces the spell's whole list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellDef {
    pub target: Target,
    pub like: Option<i64>,
    pub name: Option<String>,
    pub short: Option<String>,
    pub desc: Option<Vec<String>>,
    pub level: Option<u16>,
    pub mana: Option<i16>,
    pub energy: Option<u16>,
    pub diff: Option<i16>,
    pub duration: Option<i16>,
    pub minval: Option<i16>,
    pub maxval: Option<i16>,
    pub levelcap: Option<i16>,
    pub magery: Option<Magery>,
    pub magelvl: Option<i16>,
    /// The cast texts' message record.
    pub msgnum: Option<i64>,
    pub abilities: Option<Vec<(Ability, i16)>>,
}

/// `sm.define.monster`: a new monster kind, built from scratch (every field not given takes
/// its default: no armour, no attacks, no items).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterDef {
    pub number: i64,
    pub name: String,
    pub desc: Vec<String>,
    pub gender: Gender,
    pub alignment: Alignment,
    pub level: u32,
    pub exp: i32,
    pub maxhp: i16,
    pub hpregen: i16,
    pub energy: u16,
    pub ac: i16,
    pub dr: i16,
    pub magicres: i16,
    pub bsdefense: u8,
    pub followpct: i16,
    pub charmlvl: u16,
    pub charmres: i16,
    pub undead: bool,
    pub maxalive: u16,
    pub regenhrs: u8,
    pub montype: MonsterType,
    pub genindex: i16,
    pub weapon: i32,
    pub wornitem: i32,
    pub abilities: Vec<(Ability, i16)>,
    pub attacks: Vec<MonsterAttackDef>,
    /// Items it may carry, each by its own chance: (item, uses, percent).
    pub items: Vec<(i32, i16, u8)>,
    /// The most coins of each kind it carries; each is rolled from 0 to this.
    pub cash: Coins,
    /// Messages: its arrival line, and its death line (the third text); 0: the game's own.
    pub arrivemsg: i32,
    pub deathmsg: i32,
    /// Text blocks: ASK's keywords (its link the greeting), and its random names; 0: none.
    pub talktext: i32,
    pub namelist: i32,
}

/// One of a defined monster's attacks: a normal (weapon) attack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterAttackDef {
    /// This attack's own percent chance; the attacks' chances add up to 100.
    pub pct: u8,
    pub accuracy: i16,
    pub min: i16,
    pub max: i16,
    pub energy: i16,
    /// Messages for a hit, a deflection or dodge, and a miss; 0: the game's own wording.
    pub hitmsg: i32,
    pub defmsg: i32,
    pub missmsg: i32,
}

/// A monster description's longest line, and its most lines.
pub const MONSTER_DESC_WIDTH: usize = 70;
pub const MONSTER_DESC_LINES: usize = 4;

/// `sm.define.text`: a new block, or a stock one replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDef {
    pub target: Target,
    pub text: String,
    pub link: i64,
}

/// `sm.define.message`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageDef {
    pub target: Target,
    pub texts: [String; 3],
}

/// `sm.define.help`: a HELP topic, new or replacing a stock one with the same words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpDef {
    pub words: String,
    pub text: String,
}

/// `sm.define.room`: a change to a room already in the world, naming only the fields it
/// sets. Several changes to one room apply in load order, each over the last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomDef {
    pub map: u32,
    pub room: u32,
    /// A new room (`id`), not a change to one in the world.
    pub new: bool,
    /// The exits given, by direction index: where each leads and its type, or cleared.
    pub exits: Vec<(usize, ExitDef)>,
    pub name: Option<String>,
    pub desc: Option<Vec<String>>,
    pub mapfile: Option<String>,
    pub room_type: Option<RoomType>,
    /// The flags a script may set; the game's own (owned, specific monster alive) are kept.
    pub flags: Option<RoomFlags>,
    pub light: Option<i16>,
    pub shopnum: Option<i32>,
    pub ganghouse: Option<GangHouse>,
    pub mongroup: Option<i16>,
    pub minlevel: Option<i16>,
    pub maxlevel: Option<i16>,
    pub genmonster: Option<i32>,
    pub specmon: Option<i32>,
    pub maxmonsters: Option<u8>,
    pub regendelay: Option<i16>,
    pub areamax: Option<i16>,
    pub ctlroom: Option<u32>,
    pub roomspell: Option<i16>,
    pub picktrap: Option<i16>,
    pub cmdtext: Option<i32>,
    pub protmsg: Option<i32>,
    pub deathroom: Option<u32>,
    pub huproom: Option<u32>,
    pub placed: Option<Vec<i32>>,
}

/// Where a room definition's exit leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitTo {
    /// A room by map and number.
    Room { map: u32, room: u32 },
    /// A room a definition names (`'trade_road_2'`, scoped to the pack); the collector puts
    /// its map and number in when the scripts have loaded.
    Named(String),
    /// No exit (`west = false`).
    Clear,
}

/// One exit a room definition gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitDef {
    /// Where it leads.
    pub to: ExitTo,
    /// Its type and settings; `None` for a plain exit, which is a Map Change when it leads to
    /// another map. A `map_change` exit's map is filled in from `to` when it applies.
    pub params: Option<ExitParams>,
    /// A hidden exit's `search_bonus`, added to the chance a search finds it. It has no place
    /// in the record, whose four parameters a hidden exit uses; the engine keeps it beside
    /// the exit ([`Definitions::exit_search_bonuses`]).
    pub search_bonus: i16,
}

impl ExitDef {
    /// A plain exit to `to`.
    pub fn plain(to: ExitTo) -> Self {
        ExitDef {
            to,
            params: None,
            search_bonus: 0,
        }
    }
}

/// The exit types a definition can give, by name, each with the settings it takes.
pub const EXIT_TYPES: [(&str, &[&str]); 25] = [
    ("normal", &[]),
    ("spell", &[]),
    ("key", &["key", "lock", "pick_bonus", "open_steps"]),
    ("item", &["item", "refused", "message"]),
    ("toll", &["gold"]),
    ("action", &["message"]),
    (
        "hidden",
        &[
            "search",
            "search_bonus",
            "blocks",
            "any_order",
            "opened",
            "name",
        ],
    ),
    ("door", &["lock", "bonus", "open_steps", "key"]),
    ("map_change", &[]),
    ("trap", &["damage", "state", "message", "disarm_failed"]),
    ("text", &["words", "message"]),
    ("gate", &["lock", "bonus", "open_steps", "key"]),
    ("remote", &["words", "action", "exit", "message", "item"]),
    ("class", &["only", "barred"]),
    ("race", &["only", "barred"]),
    ("level", &["min", "max"]),
    ("timed", &["message", "steps", "state"]),
    ("ticket", &[]),
    ("user_count", &[]),
    ("block_guard", &[]),
    ("alignment", &["min", "max"]),
    ("delay", &[]),
    ("cast", &["spell", "after", "message", "look"]),
    ("ability", &["ability", "min", "max", "refused"]),
    ("spell_trap", &["spell", "state", "disarmed", "message"]),
];

/// The lock states by name.
const LOCKS: [(&str, Lock); 3] = [
    ("open", Lock::Open),
    ("closed", Lock::Closed),
    ("locked", Lock::Locked),
];

/// The trap states by name.
const TRAP_STATES: [(&str, TrapState); 5] = [
    ("armed", TrapState::Armed),
    ("disarmed", TrapState::Disarmed),
    ("hidden", TrapState::Hidden),
    ("armed_throws", TrapState::ArmedThrows),
    ("disarmed_throws", TrapState::DisarmedThrows),
];

/// The exit directions by name, each with its index in a room's exits.
pub const EXIT_DIRECTIONS: [(&str, &str, usize); 10] = [
    ("north", "n", 0),
    ("south", "s", 1),
    ("east", "e", 2),
    ("west", "w", 3),
    ("northeast", "ne", 4),
    ("northwest", "nw", 5),
    ("southeast", "se", 6),
    ("southwest", "sw", 7),
    ("up", "u", 8),
    ("down", "d", 9),
];

/// A room description's longest line, and its most lines.
pub const DESC_WIDTH: usize = 70;
pub const DESC_LINES: usize = 7;

/// `text` as a room description: the words in lines of at most [`DESC_WIDTH`] characters,
/// at most [`DESC_LINES`] of them.
pub fn wrap_desc(text: &str) -> Result<Vec<String>, String> {
    wrap_lines(text, DESC_WIDTH, DESC_LINES, "a room")
}

/// `text`'s words in lines of at most `width` characters, at most `most` of them (`whose`
/// is what the lines describe, for the error).
fn wrap_lines(text: &str, width: usize, most: usize, whose: &str) -> Result<Vec<String>, String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if word.len() > width {
            return Err(format!(
                "the word `{word}` is longer than a line ({width} characters)"
            ));
        }
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.len() > most {
        return Err(format!(
            "the description takes {} lines of {width} characters; {whose} has {most}",
            lines.len()
        ));
    }
    Ok(lines)
}

/// The room events a script can hook (`sm.room.on`, or `on` in `sm.define.room`).
pub const ROOM_EVENTS: [&str; 6] = [
    "before_enter",
    "after_enter",
    "before_exit",
    "after_exit",
    "tick",
    "before_spawn",
];

/// The room flags a script may set, by name.
pub const ROOM_FLAGS: [(&str, RoomFlags); 5] = [
    ("protected", RoomFlags::PROTECTED),
    ("patrol", RoomFlags::PATROL),
    ("cleanup", RoomFlags::CLEANUP),
    ("entryspell", RoomFlags::ENTRYSPELL),
    ("ganghouse", RoomFlags::GANGHOUSE),
];

/// The room flags the game keeps for itself.
const GAME_ROOM_FLAGS: RoomFlags = RoomFlags::OWNED.union(RoomFlags::SPECALIVE);

/// Everything the scripts defined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Definitions {
    pub classes: Vec<ClassDef>,
    pub items: Vec<ItemDef>,
    pub shops: Vec<ShopDef>,
    pub spells: Vec<SpellDef>,
    pub monsters: Vec<MonsterDef>,
    pub texts: Vec<TextDef>,
    pub messages: Vec<MessageDef>,
    pub help: Vec<HelpDef>,
    pub rooms: Vec<RoomDef>,
    /// Script tags on records (`tags = { "thrown" }`), by kind and number.
    pub tags: BTreeMap<(Kind, i64), Vec<String>>,
}

#[derive(Default)]
struct State {
    defs: Definitions,
    lock: IdLock,
    stock: StockNames,
    /// Names given numbers through `sm.id` or a definition's `id`.
    named: BTreeSet<(Kind, String)>,
    /// Names a definition defined.
    defined: BTreeSet<(Kind, String)>,
    /// The pack of the script making the current call (`None` for a loose script), whose
    /// names are `pack:name` in the lock.
    pack: Option<String>,
    /// Bare names a pack took over this load (their numbers moved to `pack:name`).
    taken_over: BTreeMap<(Kind, String), String>,
}

/// The definitions being collected while scripts load.
#[derive(Clone)]
pub struct Collector(Rc<RefCell<State>>);

/// Puts `sm.define`, `sm.id` and `sm.stock` into `lua`, over `lock` and `stock`.
pub fn install(lua: &Lua, lock: IdLock, stock: StockNames) -> mlua::Result<Collector> {
    let col = Collector(Rc::new(RefCell::new(State {
        lock,
        stock,
        ..State::default()
    })));
    let sm = sm_table(lua)?;
    let define = lua.create_table()?;
    let id = lua.create_table()?;
    let stock_t = lua.create_table()?;
    for kind in Kind::ALL {
        let c = col.clone();
        if kind == Kind::Room {
            // a room is named on its map
            id.raw_set(
                kind.word(),
                lua.create_function(move |lua, (name, map): (String, u32)| {
                    c.0.borrow_mut().pack = script_pack(lua);
                    c.name_room(&name, map)
                })?,
            )?;
            continue;
        }
        id.raw_set(
            kind.word(),
            lua.create_function(move |lua, name: String| {
                c.note_caller(lua);
                c.name_number(kind, &name, None)
            })?,
        )?;
        if kind == Kind::Map {
            // maps have no names in the world to look up
            continue;
        }
        let c = col.clone();
        stock_t.raw_set(
            kind.word(),
            lua.create_function(move |_, name: String| {
                c.0.borrow()
                    .stock
                    .lookup(kind, &name)
                    .map_err(mlua::Error::runtime)
            })?,
        )?;
    }
    let c = col.clone();
    define.raw_set(
        "class",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.class(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "item",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.item(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "shop",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.shop(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "spell",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.spell(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "monster",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.monster(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "text",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.text(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "message",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.message(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "help",
        lua.create_function(move |lua, t: Table| {
            c.note_caller(lua);
            c.help(&t)
        })?,
    )?;
    let c = col.clone();
    define.raw_set(
        "room",
        lua.create_function(move |lua, t: Table| {
            // the running world's prelude wraps this one, for `on`: look past it
            c.0.borrow_mut().pack = script_pack(lua);
            c.room(&t)
        })?,
    )?;
    // the next free numbers, for reading: a definition's `id` (or `sm.id`) is what keeps one
    let map_t = lua.create_table()?;
    let c = col.clone();
    map_t.raw_set(
        "next",
        lua.create_function(move |_, ()| {
            let st = c.0.borrow();
            Ok(st.lock.next_map(&|n| st.stock.has(Kind::Map, n)))
        })?,
    )?;
    let c = col.clone();
    map_t.raw_set(
        "next_room",
        lua.create_function(move |_, map: u32| {
            let st = c.0.borrow();
            Ok(st.lock.next_room(map, st.stock.first_free_room(map)))
        })?,
    )?;
    let c = col.clone();
    map_t.raw_set(
        "exists",
        lua.create_function(move |_, map: u32| Ok(c.0.borrow().stock.has_map(map)))?,
    )?;
    sm.raw_set("map", map_t)?;
    sm.raw_set("define", define)?;
    sm.raw_set("id", id)?;
    sm.raw_set("stock", stock_t)?;
    // While definitions are collected there is no game: what a script registers for run
    // time (hooks, commands, clauses, loot tables) is accepted and dropped here, so its
    // top level runs; the engine puts the real functions in place when it runs the scripts.
    lua.load(
        "local sm = ...
             local function nothing() end
             sm.on = sm.on or nothing
             sm.command = sm.command or nothing
             sm.clause = sm.clause or nothing
             sm.loot = sm.loot or { table = nothing }
             sm.room = sm.room or { on = nothing }
             -- pack events: declared for real when the scripts run; here the function
             -- that fires one does nothing
             sm.event = sm.event or function() return nothing end
             sm.events = sm.events or function() return {} end
             sm.listening = sm.listening or function() return false end
             sm.now = sm.now or function() return 0 end
             sm.debug_write = sm.debug_write or function() return false end
             -- RNG_guard is asked for when the scripts run (the engine's prelude): nil
             -- here, so a pack doesn't take it for a server without it (false)
             sm.rng_guard = sm.rng_guard or nothing
             sm.tier = sm.tier or function() return 'load' end",
    )
    .set_name("=silvermere.define_stubs")
    .call::<()>(sm.clone())?;
    Ok(col)
}

/// The pack of the script that called into Rust: the file of the Lua function one level up
/// the stack (`@packs/<name>/...`, as the loader names chunks). Asked at the call, not at
/// load, so a hook that names a record at run time gets its own pack too.
pub fn caller_pack(lua: &Lua) -> Option<String> {
    let source = lua
        .inspect_stack(1, |d| d.source().source.map(|s| s.into_owned()))
        .flatten()?;
    crate::pack::pack_of(source.strip_prefix('@')?).map(str::to_string)
}

/// The pack of the nearest script file on the stack: like [`caller_pack`], but looking past
/// the prelude's own functions (`=silvermere.*`), for operations a script reaches through
/// them, such as `sm.saved`. `None` for a loose script, or when no script is calling.
pub fn script_pack(lua: &Lua) -> Option<String> {
    for level in 1..64 {
        let source = lua.inspect_stack(level, |d| d.source().source.map(|s| s.into_owned()))?;
        if let Some(path) = source.as_deref().and_then(|s| s.strip_prefix('@')) {
            return crate::pack::pack_of(path).map(str::to_string);
        }
    }
    None
}

fn sm_table(lua: &Lua) -> mlua::Result<Table> {
    match lua.globals().raw_get::<Value>("sm")? {
        Value::Table(t) => Ok(t),
        _ => {
            let t = lua.create_table()?;
            lua.globals().raw_set("sm", t.clone())?;
            Ok(t)
        }
    }
}

fn err(what: &str, problem: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(format!("sm.define.{what}: {problem}"))
}

fn opt<T: mlua::FromLua>(t: &Table, what: &str, key: &str) -> mlua::Result<Option<T>> {
    t.get::<Option<T>>(key)
        .map_err(|e| err(what, format!("`{key}`: {e}")))
}

fn text_lines(t: &Table, what: &str, key: &str, max: usize) -> mlua::Result<Option<Vec<String>>> {
    let Some(v) = opt::<Value>(t, what, key)? else {
        return Ok(None);
    };
    let lines: Vec<String> = match v {
        Value::String(s) => s.to_str()?.lines().map(str::to_string).collect(),
        Value::Table(list) => list
            .sequence_values::<String>()
            .collect::<mlua::Result<_>>()?,
        _ => return Err(err(what, format!("`{key}` is a string or a list of lines"))),
    };
    if lines.len() > max {
        return Err(err(what, format!("`{key}` has at most {max} lines")));
    }
    Ok(Some(lines))
}

fn by_name<T: Copy + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    all.iter()
        .copied()
        .find(|v| format!("{v:?}").eq_ignore_ascii_case(name))
}

/// As [`by_name`], ignoring spaces, `-` and `_` (`'chaotic evil'` is `ChaoticEvil`).
fn by_loose_name<T: Copy + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    let squash = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect()
    };
    let want = squash(name);
    all.iter()
        .copied()
        .find(|v| squash(&format!("{v:?}")) == want)
}

/// The names of `all`, for an error: `Good, Evil, ...`.
fn names_of<T: std::fmt::Debug>(all: &[T]) -> String {
    all.iter()
        .map(|v| format!("{v:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A monster's `cash`: the most of each coin, `{ gold = 3, silver = 20 }`.
fn monster_cash(t: &Table, w: &str) -> mlua::Result<Coins> {
    let Some(c) = opt::<Table>(t, w, "cash")? else {
        return Ok(Coins::default());
    };
    for pair in c.pairs::<Value, Value>() {
        let (k, _) = pair?;
        let ok = matches!(&k, Value::String(s)
            if matches!(s.to_str().as_deref(), Ok("copper" | "silver" | "gold" | "platinum" | "runic")));
        if !ok {
            return Err(err(
                w,
                format!(
                    "`cash` takes copper, silver, gold, platinum and runic, not `{}`",
                    k.to_string().unwrap_or_default()
                ),
            ));
        }
    }
    let at = format!("{w} cash");
    let most = i64::from(u32::MAX);
    Ok(Coins {
        copper: ranged(&c, &at, "copper", 0, most, 0)?,
        silver: ranged(&c, &at, "silver", 0, most, 0)?,
        gold: ranged(&c, &at, "gold", 0, most, 0)?,
        platinum: ranged(&c, &at, "platinum", 0, most, 0)?,
        runic: ranged(&c, &at, "runic", 0, most, 0)?,
    })
}

/// A whole number field in `lo..=hi`, or `default` when not given.
fn ranged<T>(t: &Table, what: &str, key: &str, lo: i64, hi: i64, default: T) -> mlua::Result<T>
where
    T: TryFrom<i64>,
{
    let Some(v) = opt::<i64>(t, what, key)? else {
        return Ok(default);
    };
    if v < lo || v > hi {
        return Err(err(what, format!("`{key}` is {lo} to {hi}, not {v}")));
    }
    T::try_from(v).map_err(|_| err(what, format!("`{key}` is {lo} to {hi}")))
}

fn abilities(t: &Table, what: &str, max: usize) -> mlua::Result<Vec<(Ability, i16)>> {
    let Some(list) = opt::<Table>(t, what, "abilities")? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in list.sequence_values::<Table>() {
        let entry = entry?;
        let name: String = entry
            .get("name")
            .map_err(|_| err(what, "an ability is { name = \"...\", value = n }"))?;
        let value: i16 = entry.get::<Option<i16>>("value")?.unwrap_or(0);
        let a = by_name(Ability::ALL, &name)
            .filter(|&a| a != Ability::None)
            .ok_or_else(|| err(what, format!("unknown ability `{name}`")))?;
        out.push((a, value));
    }
    if out.len() > max {
        return Err(err(what, format!("at most {max} abilities")));
    }
    Ok(out)
}

impl Collector {
    /// Notes the calling script's pack for the names this call gives.
    fn note_caller(&self, lua: &Lua) {
        self.0.borrow_mut().pack = caller_pack(lua);
    }

    fn name_number(&self, kind: Kind, name: &str, wanted: Option<i64>) -> mlua::Result<i64> {
        let mut st = self.0.borrow_mut();
        let name = &scoped(st.pack.as_deref(), name);
        match name.split_once(':') {
            // a pack's name takes over the bare one, unless a loose script uses it
            Some((pack, local)) => {
                let bare = (kind, local.to_string());
                if !st.named.contains(&bare) && st.lock.take_over(kind, name) {
                    st.taken_over.insert(bare, pack.to_string());
                }
            }
            None => {
                if let Some(pack) = st.taken_over.get(&(kind, name.clone())) {
                    return Err(mlua::Error::runtime(format!(
                        "{kind} name `{name}`: pack `{pack}` took over its number as                          `{pack}:{name}`, and a loose script still uses it; rename one"
                    )));
                }
            }
        }
        let State { lock, stock, .. } = &mut *st;
        let n = lock
            .assign(kind, name, wanted, &|k, n| stock.has(k, n))
            .map_err(|e: IdError| mlua::Error::runtime(e.to_string()))?;
        st.named.insert((kind, name.to_string()));
        Ok(n)
    }

    /// The number of the room named `name` on map `map`, kept in the lock.
    fn name_room(&self, name: &str, map: u32) -> mlua::Result<u32> {
        if map == 0 {
            return Err(mlua::Error::runtime(format!(
                "room name `{name}`: map 0 isn't a map"
            )));
        }
        let mut st = self.0.borrow_mut();
        let name = scoped(st.pack.as_deref(), name);
        let first_free = st.stock.first_free_room(map);
        let r = st
            .lock
            .assign_room(&name, map, first_free)
            .map_err(|e: IdError| mlua::Error::runtime(e.to_string()))?;
        st.named.insert((Kind::Room, name));
        Ok(r)
    }

    /// The record a definition is for: `id` (a new record, `number` pins its number) or
    /// `change` (a record already in the world).
    fn target(&self, t: &Table, kind: Kind, what: &str) -> mlua::Result<Target> {
        let id: Option<String> = opt(t, what, "id")?;
        let change: Option<i64> = opt(t, what, "change")?;
        let number: Option<i64> = opt(t, what, "number")?;
        match (id, change) {
            (Some(id), None) => {
                let n = self.name_number(kind, &id, number)?;
                let mut st = self.0.borrow_mut();
                let key = scoped(st.pack.as_deref(), &id);
                if !st.defined.insert((kind, key)) {
                    return Err(err(what, format!("`{id}` is defined twice")));
                }
                Ok(Target::New(n))
            }
            (None, Some(n)) => {
                if !self.0.borrow().stock.has(kind, n) {
                    return Err(err(
                        what,
                        format!("change = {n}: the world has no {kind} {n}"),
                    ));
                }
                Ok(Target::Change(n))
            }
            _ => Err(err(
                what,
                "give `id` for a new record or `change` for one in the world",
            )),
        }
    }

    fn tags(&self, t: &Table, what: &str, kind: Kind, n: i64) -> mlua::Result<()> {
        if let Some(list) = opt::<Table>(t, what, "tags")? {
            let tags: Vec<String> = list
                .sequence_values::<String>()
                .collect::<mlua::Result<_>>()?;
            if !tags.is_empty() {
                self.0
                    .borrow_mut()
                    .defs
                    .tags
                    .entry((kind, n))
                    .or_default()
                    .extend(tags);
            }
        }
        Ok(())
    }

    fn class(&self, t: &Table) -> mlua::Result<()> {
        let w = "class";
        let target = self.target(t, Kind::Class, w)?;
        let name: Option<String> = opt(t, w, "name")?;
        if let Some(n) = &name
            && (n.is_empty() || n.len() > 29)
        {
            return Err(err(w, "a class name is 1-29 characters"));
        }
        if matches!(target, Target::New(_)) && name.is_none() {
            return Err(err(w, "a new class needs a `name`"));
        }
        let hp = match opt::<String>(t, w, "hp")? {
            None => None,
            Some(s) => Some(
                s.split_once('-')
                    .and_then(|(a, b)| {
                        Some((a.trim().parse::<i16>().ok()?, b.trim().parse::<i16>().ok()?))
                    })
                    .filter(|&(lo, hi)| lo >= 1 && hi >= lo)
                    .ok_or_else(|| err(w, format!("hp `{s}` is not a range like \"5-9\"")))?,
            ),
        };
        let exp: Option<i16> = opt(t, w, "exp")?;
        if exp.is_some_and(|e| !(1..=1000).contains(&e)) {
            return Err(err(w, "exp is a percentage, 100 for a Warrior's"));
        }
        let magic =
            match opt::<String>(t, w, "magic")? {
                None => None,
                Some(s) if s.eq_ignore_ascii_case("none") => Some((Magery::None, 0)),
                Some(s) => {
                    let parsed = s.split_once('-').and_then(|(m, l)| {
                        Some((
                            by_name(Magery::ALL, m.trim())?,
                            l.trim()
                                .parse::<i16>()
                                .ok()
                                .filter(|l| (1..=3).contains(l))?,
                        ))
                    });
                    Some(parsed.ok_or_else(|| {
                        err(w, format!("magic `{s}` is like \"Mage-1\" or \"None\""))
                    })?)
                }
            };
        let fighting: Option<i16> = opt(t, w, "fighting")?;
        if fighting.is_some_and(|f| !(1..=5).contains(&f)) {
            return Err(err(w, "fighting is 1-5"));
        }
        let weapons = match opt::<String>(t, w, "weapons")? {
            None => None,
            Some(s) => Some(
                by_name(WeaponClass::ALL, &s)
                    .ok_or_else(|| err(w, format!("unknown weapon class `{s}`")))?,
            ),
        };
        let armour = match opt::<String>(t, w, "armour")? {
            None => None,
            Some(s) => Some(
                by_name(ArmourType::ALL, &s)
                    .ok_or_else(|| err(w, format!("unknown armour type `{s}`")))?,
            ),
        };
        if let Target::New(_) = target
            && (hp.is_none()
                || exp.is_none()
                || magic.is_none()
                || fighting.is_none()
                || weapons.is_none()
                || armour.is_none())
        {
            return Err(err(
                w,
                "a new class needs hp, exp, magic, fighting, weapons and armour",
            ));
        }
        let abilities = abilities(t, w, silvermere_types::NRECABILS)?;
        let titles = match opt::<Table>(t, w, "titles")? {
            None => None,
            Some(ranks) => {
                let id: String =
                    opt(t, w, "id")?.unwrap_or_else(|| format!("class_{}", target.number()));
                let block = self.name_number(Kind::Text, &format!("{id}_titles"), None)?;
                Some((block, titles_text(&ranks)?))
            }
        };
        let def = ClassDef {
            target,
            name,
            hp,
            exp,
            magic,
            fighting,
            weapons,
            armour,
            abilities,
            titles,
        };
        self.0.borrow_mut().defs.classes.push(def);
        Ok(())
    }

    fn item(&self, t: &Table) -> mlua::Result<()> {
        let w = "item";
        let target = self.target(t, Kind::Item, w)?;
        let like: Option<i64> = opt(t, w, "like")?;
        if let Target::New(_) = target {
            match like {
                None => return Err(err(w, "a new item needs `like`, the item it copies")),
                Some(l)
                    if !self.0.borrow().stock.has(Kind::Item, l)
                        && !self.defined_number(Kind::Item, l) =>
                {
                    return Err(err(w, format!("like = {l}: no such item")));
                }
                _ => {}
            }
        }
        let weapon_type = match opt::<String>(t, w, "weapon_type")? {
            None => None,
            Some(s) => Some(
                by_name(WeaponType::ALL, &s)
                    .ok_or_else(|| err(w, format!("unknown weapon type `{s}`")))?,
            ),
        };
        let currency = match opt::<String>(t, w, "currency")? {
            None => None,
            Some(s) => Some(
                by_name(Currency::ALL, &s)
                    .ok_or_else(|| err(w, format!("unknown currency `{s}`")))?,
            ),
        };
        let classes: Option<Vec<i64>> = match opt::<Table>(t, w, "classes")? {
            None => None,
            Some(list) => {
                let v: Vec<i64> = list.sequence_values::<i64>().collect::<mlua::Result<_>>()?;
                if v.len() > 10 {
                    return Err(err(w, "at most 10 classes"));
                }
                Some(v)
            }
        };
        let number = target.number();
        let def = ItemDef {
            like,
            name: opt(t, w, "name")?,
            desc: text_lines(t, w, "desc", 6)?,
            cost: opt(t, w, "cost")?,
            currency,
            weapon_type,
            mindmg: opt(t, w, "mindmg")?,
            maxdmg: opt(t, w, "maxdmg")?,
            speed: opt(t, w, "speed")?,
            accuracy: opt(t, w, "accuracy")?,
            strreq: opt(t, w, "strreq")?,
            weight: opt(t, w, "weight")?,
            limit: opt(t, w, "limit")?,
            ac: opt(t, w, "ac")?,
            dr: opt(t, w, "dr")?,
            classes,
            abilities: abilities(t, w, silvermere_types::NITEMABILS)?,
            target,
        };
        if let (Some(lo), Some(hi)) = (def.mindmg, def.maxdmg)
            && lo > hi
        {
            return Err(err(w, "mindmg is above maxdmg"));
        }
        self.tags(t, w, Kind::Item, number)?;
        self.0.borrow_mut().defs.items.push(def);
        Ok(())
    }

    fn defined_number(&self, kind: Kind, n: i64) -> bool {
        let st = self.0.borrow();
        st.defined
            .iter()
            .any(|(k, name)| *k == kind && st.lock.get(kind, name) == Some(n))
    }

    fn shop(&self, t: &Table) -> mlua::Result<()> {
        let w = "shop";
        let target = self.target(t, Kind::Shop, w)?;
        let like: Option<i64> = opt(t, w, "like")?;
        if matches!(target, Target::New(_)) && like.is_none() {
            return Err(err(w, "a new shop needs `like`, the shop it copies"));
        }
        let items: Vec<i64> = match opt::<Table>(t, w, "items")? {
            None => Vec::new(),
            Some(list) => list.sequence_values::<i64>().collect::<mlua::Result<_>>()?,
        };
        if items.len() > silvermere_types::NSHOPITEMS {
            return Err(err(
                w,
                format!("at most {} items", silvermere_types::NSHOPITEMS),
            ));
        }
        let def = ShopDef {
            target,
            like,
            name: opt(t, w, "name")?,
            items,
        };
        self.0.borrow_mut().defs.shops.push(def);
        Ok(())
    }

    fn spell(&self, t: &Table) -> mlua::Result<()> {
        let w = "spell";
        let target = self.target(t, Kind::Spell, w)?;
        let like: Option<i64> = opt(t, w, "like")?;
        if let Target::New(_) = target {
            match like {
                None => return Err(err(w, "a new spell needs `like`, the spell it copies")),
                Some(l)
                    if !self.0.borrow().stock.has(Kind::Spell, l)
                        && !self.defined_number(Kind::Spell, l) =>
                {
                    return Err(err(w, format!("like = {l}: no such spell")));
                }
                _ => {}
            }
        }
        let name: Option<String> = opt(t, w, "name")?;
        if name.as_ref().is_some_and(|n| n.is_empty() || n.len() > 29) {
            return Err(err(w, "a spell name is 1-29 characters"));
        }
        let short: Option<String> = opt(t, w, "short")?;
        if let Some(s) = &short
            && (s.is_empty() || s.len() > 5 || s.contains(char::is_whitespace))
        {
            return Err(err(w, "a spell's short name is 1-5 characters, no spaces"));
        }
        let desc = text_lines(t, w, "desc", 2)?;
        if desc
            .as_ref()
            .is_some_and(|d| d.iter().any(|l| l.len() > 50))
        {
            return Err(err(w, "a description line is at most 50 characters"));
        }
        let magery = match opt::<String>(t, w, "magery")? {
            None => None,
            Some(s) => Some(
                by_name(Magery::ALL, &s).ok_or_else(|| err(w, format!("unknown magery `{s}`")))?,
            ),
        };
        // an empty list clears the copied spell's abilities
        let abilities = match opt::<Value>(t, w, "abilities")? {
            None => None,
            Some(_) => Some(abilities(t, w, silvermere_types::NRECABILS)?),
        };
        let def = SpellDef {
            like,
            name,
            short,
            desc,
            level: opt(t, w, "level")?,
            mana: opt(t, w, "mana")?,
            energy: opt(t, w, "energy")?,
            diff: opt(t, w, "diff")?,
            duration: opt(t, w, "duration")?,
            minval: opt(t, w, "minval")?,
            maxval: opt(t, w, "maxval")?,
            levelcap: opt(t, w, "levelcap")?,
            magery,
            magelvl: opt(t, w, "magelvl")?,
            msgnum: opt(t, w, "msgnum")?,
            abilities,
            target,
        };
        if def.mana.is_some_and(|m| m < 0) {
            return Err(err(w, "mana is 0 or more"));
        }
        if def.duration.is_some_and(|d| d < 0) {
            return Err(err(w, "duration is 0 or more rounds"));
        }
        self.0.borrow_mut().defs.spells.push(def);
        Ok(())
    }

    /// Whether `n` is a number of `kind` named this load (by `sm.id` or a definition's
    /// `id`): [`Collector::finish`] checks every such name is defined.
    fn named_number(&self, kind: Kind, n: i64) -> bool {
        let st = self.0.borrow();
        st.named
            .iter()
            .any(|(k, name)| *k == kind && st.lock.get(kind, name) == Some(n))
    }

    /// A message number an attack names: 0 (the game's own wording), or one in the world,
    /// defined, or named this load.
    fn attack_message(&self, a: &Table, what: &str, key: &str) -> mlua::Result<i32> {
        self.monster_ref(a, what, key, Kind::Message)
    }

    /// A number of `kind` a monster names: 0 (none), or one in the world, defined, or
    /// named this load (defined later in the scripts).
    fn monster_ref(&self, t: &Table, what: &str, key: &str, kind: Kind) -> mlua::Result<i32> {
        let n: i32 = opt::<i32>(t, what, key)?.unwrap_or(0);
        let n64 = i64::from(n);
        if n != 0
            && !self.0.borrow().stock.has(kind, n64)
            && !self.defined_number(kind, n64)
            && !self.named_number(kind, n64)
        {
            let name = if kind == Kind::Text {
                "text block"
            } else {
                kind.word()
            };
            return Err(err(what, format!("{key} = {n}: no such {name}")));
        }
        Ok(n)
    }

    /// A monster's `attacks`: up to 5, normal only, their chances adding up to 100.
    fn monster_attacks(&self, t: &Table, w: &str) -> mlua::Result<Vec<MonsterAttackDef>> {
        let Some(list) = opt::<Table>(t, w, "attacks")? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for (i, a) in list.sequence_values::<Table>().enumerate() {
            let a = a.map_err(|_| err(w, "each attack is a table: { pct = 60, min = 1, ... }"))?;
            let at = format!("{w} attack {}", i + 1);
            let kind = opt::<String>(&a, &at, "kind")?.unwrap_or_else(|| "normal".into());
            match kind.to_ascii_lowercase().as_str() {
                "normal" => {}
                "spell" | "rob" => {
                    return Err(err(
                        &at,
                        format!("`{kind}` attacks aren't supported yet: only `normal`"),
                    ));
                }
                _ => return Err(err(&at, format!("unknown attack kind `{kind}`"))),
            }
            let pct: i64 = opt(&a, &at, "pct")?
                .ok_or_else(|| err(&at, "an attack needs `pct`, its percent chance"))?;
            if !(1..=100).contains(&pct) {
                return Err(err(&at, format!("`pct` is 1 to 100, not {pct}")));
            }
            let i16max = i64::from(i16::MAX);
            let min: i16 = ranged(&a, &at, "min", 0, i16max, 0)?;
            let max: i16 = ranged(&a, &at, "max", 0, i16max, 0)?;
            if min > max {
                return Err(err(&at, "`min` is above `max`"));
            }
            let energy: i64 = opt(&a, &at, "energy")?
                .ok_or_else(|| err(&at, "an attack needs `energy`, what one blow costs"))?;
            if !(1..=i16max).contains(&energy) {
                return Err(err(&at, format!("`energy` is 1 to {i16max}, not {energy}")));
            }
            out.push(MonsterAttackDef {
                pct: pct as u8,
                accuracy: ranged(&a, &at, "accuracy", 0, i16max, 0)?,
                min,
                max,
                energy: energy as i16,
                hitmsg: self.attack_message(&a, &at, "hitmsg")?,
                defmsg: self.attack_message(&a, &at, "defmsg")?,
                missmsg: self.attack_message(&a, &at, "missmsg")?,
            });
        }
        if out.len() > silvermere_types::NMONATTACKS {
            return Err(err(
                w,
                format!("at most {} attacks", silvermere_types::NMONATTACKS),
            ));
        }
        let total: u32 = out.iter().map(|a| u32::from(a.pct)).sum();
        if !out.is_empty() && total != 100 {
            return Err(err(
                w,
                format!("the attacks' `pct` add up to {total}; they must add up to 100"),
            ));
        }
        Ok(out)
    }

    /// A monster's `items`: up to 10, each `{ item = n, pct = p, uses = u }`.
    fn monster_items(&self, t: &Table, w: &str) -> mlua::Result<Vec<(i32, i16, u8)>> {
        let Some(list) = opt::<Table>(t, w, "items")? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for (i, e) in list.sequence_values::<Table>().enumerate() {
            let e = e.map_err(|_| err(w, "each item is a table: { item = n, pct = p }"))?;
            let at = format!("{w} item {}", i + 1);
            let item: i32 = opt(&e, &at, "item")?.ok_or_else(|| err(&at, "give `item`"))?;
            let n = i64::from(item);
            if !self.0.borrow().stock.has(Kind::Item, n)
                && !self.defined_number(Kind::Item, n)
                && !self.named_number(Kind::Item, n)
            {
                return Err(err(&at, format!("item = {item}: no such item")));
            }
            let pct: i64 = opt(&e, &at, "pct")?
                .ok_or_else(|| err(&at, "give `pct`, the percent chance it carries the item"))?;
            if !(1..=100).contains(&pct) {
                return Err(err(&at, format!("`pct` is 1 to 100, not {pct}")));
            }
            let uses: i16 = ranged(&e, &at, "uses", 0, i64::from(i16::MAX), 0)?;
            out.push((item, uses, pct as u8));
        }
        if out.len() > silvermere_types::NMONITEMS {
            return Err(err(
                w,
                format!("at most {} items", silvermere_types::NMONITEMS),
            ));
        }
        Ok(out)
    }

    fn monster(&self, t: &Table) -> mlua::Result<()> {
        let w = "monster";
        if opt::<Value>(t, w, "change")?.is_some() {
            return Err(err(
                w,
                "changing a stock monster isn't possible yet: give `id` for a new one",
            ));
        }
        let Target::New(number) = self.target(t, Kind::Monster, w)? else {
            unreachable!("only `id` reaches here");
        };
        // the parts of a monster later steps add: refused clearly, not dropped
        for key in [
            "spells",
            "createspell",
            "deathspell",
            "group",
            "grouprole",
            "maxfollow",
            "randtext",
        ] {
            if opt::<Value>(t, w, key)?.is_some() {
                return Err(err(w, format!("`{key}` isn't supported yet")));
            }
        }
        let name: String = opt(t, w, "name")?.ok_or_else(|| err(w, "a monster needs a `name`"))?;
        if name.trim().is_empty() || name.len() > 29 {
            return Err(err(w, "a monster name is 1-29 characters"));
        }
        let desc = match opt::<Value>(t, w, "desc")? {
            None => Vec::new(),
            Some(Value::String(s)) => wrap_lines(
                &s.to_str()?,
                MONSTER_DESC_WIDTH,
                MONSTER_DESC_LINES,
                "a monster",
            )
            .map_err(|e| err(w, e))?,
            Some(_) => {
                let lines = text_lines(t, w, "desc", MONSTER_DESC_LINES)?.unwrap_or_default();
                if lines.iter().any(|l| l.len() > MONSTER_DESC_WIDTH) {
                    return Err(err(
                        w,
                        format!("a description line is at most {MONSTER_DESC_WIDTH} characters"),
                    ));
                }
                lines
            }
        };
        let gender = match opt::<String>(t, w, "gender")? {
            None => Gender::It,
            Some(s) => by_loose_name(Gender::ALL, &s).ok_or_else(|| {
                err(
                    w,
                    format!("unknown gender `{s}` ({})", names_of(Gender::ALL)),
                )
            })?,
        };
        let alignment = match opt::<String>(t, w, "alignment")? {
            None => Alignment::Neutral,
            Some(s) => by_loose_name(Alignment::ALL, &s).ok_or_else(|| {
                err(
                    w,
                    format!("unknown alignment `{s}` ({})", names_of(Alignment::ALL)),
                )
            })?,
        };
        let montype = match opt::<Value>(t, w, "montype")? {
            None => MonsterType::Lair,
            Some(Value::Integer(n)) => u16::try_from(n)
                .ok()
                .map(MonsterType::from_code)
                .filter(|m| !matches!(m, MonsterType::Unknown(_)))
                .ok_or_else(|| err(w, format!("montype = {n}: no such type")))?,
            Some(Value::String(s)) => {
                let s = s.to_str()?;
                by_loose_name(MonsterType::ALL, &s).ok_or_else(|| {
                    err(
                        w,
                        format!("unknown montype `{}` ({})", &*s, names_of(MonsterType::ALL)),
                    )
                })?
            }
            Some(_) => return Err(err(w, "`montype` is a name or a number")),
        };
        let level: u32 = opt(t, w, "level")?.ok_or_else(|| err(w, "a monster needs a `level`"))?;
        if !(1..=1000).contains(&level) {
            return Err(err(w, format!("`level` is 1 to 1000, not {level}")));
        }
        let maxhp: i64 = opt(t, w, "maxhp")?.ok_or_else(|| err(w, "a monster needs `maxhp`"))?;
        if !(1..=i64::from(i16::MAX)).contains(&maxhp) {
            return Err(err(w, format!("`maxhp` is 1 to {}, not {maxhp}", i16::MAX)));
        }
        let item = |key: &str| -> mlua::Result<i32> {
            let v: i32 = self.reference(t, w, key, Kind::Item)?.unwrap_or(0);
            Ok(v)
        };
        let i16max = i64::from(i16::MAX);
        let def = MonsterDef {
            number,
            name,
            desc,
            gender,
            alignment,
            level,
            exp: ranged(t, w, "exp", 0, i64::from(i32::MAX), 0)?,
            maxhp: maxhp as i16,
            hpregen: ranged(t, w, "hpregen", 0, i16max, 0)?,
            energy: ranged(t, w, "energy", 1, i64::from(u16::MAX), 1000)?,
            ac: ranged(t, w, "ac", 0, i16max, 0)?,
            dr: ranged(t, w, "dr", 0, i16max, 0)?,
            magicres: ranged(t, w, "magicres", 0, i16max, 0)?,
            bsdefense: ranged(t, w, "bsdefense", 0, 255, 0)?,
            followpct: ranged(t, w, "followpct", 0, 100, 0)?,
            charmlvl: ranged(t, w, "charmlvl", 0, i64::from(u16::MAX), 0)?,
            charmres: ranged(t, w, "charmres", 0, i16max, 0)?,
            undead: opt::<bool>(t, w, "undead")?.unwrap_or(false),
            maxalive: ranged(t, w, "maxalive", 0, i64::from(u16::MAX), 0)?,
            regenhrs: ranged(t, w, "regenhrs", 0, 255, 0)?,
            montype,
            genindex: ranged(t, w, "genindex", 0, i16max, 0)?,
            weapon: item("weapon")?,
            wornitem: item("wornitem")?,
            abilities: abilities(t, w, silvermere_types::NRECABILS)?,
            attacks: self.monster_attacks(t, w)?,
            items: self.monster_items(t, w)?,
            cash: monster_cash(t, w)?,
            arrivemsg: self.monster_ref(t, w, "arrivemsg", Kind::Message)?,
            deathmsg: self.monster_ref(t, w, "deathmsg", Kind::Message)?,
            talktext: self.monster_ref(t, w, "talktext", Kind::Text)?,
            namelist: self.monster_ref(t, w, "namelist", Kind::Text)?,
        };
        self.tags(t, w, Kind::Monster, number)?;
        self.0.borrow_mut().defs.monsters.push(def);
        Ok(())
    }

    /// A number naming a record of `kind`: 0 (none), or one in the world or defined.
    fn reference<T>(&self, t: &Table, what: &str, key: &str, kind: Kind) -> mlua::Result<Option<T>>
    where
        T: mlua::FromLua + Copy + Into<i64>,
    {
        let v: Option<T> = opt(t, what, key)?;
        if let Some(n) = v.map(Into::into)
            && n != 0
            && !self.0.borrow().stock.has(kind, n)
            && !self.defined_number(kind, n)
        {
            return Err(err(what, format!("{key} = {n}: no such {kind}")));
        }
        Ok(v)
    }

    fn room(&self, t: &Table) -> mlua::Result<()> {
        let w = "room";
        let id: Option<String> = opt(t, w, "id")?;
        let change: Option<Table> = opt(t, w, "change")?;
        let (map, room, new) = match (id, change) {
            (Some(id), None) => {
                let Some(map) = opt::<u32>(t, w, "map")? else {
                    return Err(err(w, format!("`{id}`: a new room needs its `map`")));
                };
                let room = self.name_room(&id, map)?;
                let mut st = self.0.borrow_mut();
                let key = scoped(st.pack.as_deref(), &id);
                if !st.defined.insert((Kind::Room, key)) {
                    return Err(err(w, format!("`{id}` is defined twice")));
                }
                if st.stock.has_room(map, room) && !st.stock.applied {
                    return Err(err(
                        w,
                        format!("`{id}`: ids.lock gives it room {map}/{room}, which the world has"),
                    ));
                }
                (map, room, true)
            }
            (None, Some(change)) => {
                let (Some(map), Some(room)) = (
                    opt::<u32>(&change, w, "map")?,
                    opt::<u32>(&change, w, "room")?,
                ) else {
                    return Err(err(w, "`change` is { map = m, room = r }"));
                };
                if !self.0.borrow().stock.has_room(map, room) {
                    return Err(err(
                        w,
                        format!(
                            "change = {{ map = {map}, room = {room} }}: the world has no such room"
                        ),
                    ));
                }
                (map, room, false)
            }
            _ => {
                return Err(err(
                    w,
                    "give `id` and `map` for a new room, or `change = { map = m, room = r }`",
                ));
            }
        };
        let has_room = |n: u32| self.0.borrow().stock.has_room(map, n);
        let exits = self.exits(t, w)?;
        // `on`: the room's hooks, which the prelude registers when the world runs
        if let Some(on) = opt::<Table>(t, w, "on")? {
            for pair in on.pairs::<Value, Value>() {
                let (k, v) = pair?;
                let event = match &k {
                    Value::String(s) => s.to_string_lossy(),
                    _ => String::new(),
                };
                if !ROOM_EVENTS.contains(&event.as_str()) {
                    return Err(err(w, format!("`on` takes {}", ROOM_EVENTS.join(", "))));
                }
                if !matches!(v, Value::Function(_)) {
                    return Err(err(w, format!("on.{event} is a function")));
                }
            }
        }
        let name: Option<String> = opt(t, w, "name")?;
        if name.as_ref().is_some_and(|n| n.is_empty() || n.len() > 52) {
            return Err(err(w, "a room name is 1-52 characters"));
        }
        // one paragraph, wrapped; or the lines as they are
        let desc = match opt::<Value>(t, w, "desc")? {
            Some(Value::String(s)) => Some(wrap_desc(&s.to_str()?).map_err(|e| err(w, e))?),
            _ => text_lines(t, w, "desc", DESC_LINES)?,
        };
        if desc
            .as_ref()
            .is_some_and(|d| d.iter().any(|l| l.len() > DESC_WIDTH))
        {
            return Err(err(w, "a description line is at most 70 characters"));
        }
        let mapfile: Option<String> = opt(t, w, "mapfile")?;
        if mapfile
            .as_ref()
            .is_some_and(|m| m.len() > 12 || m.contains(char::is_whitespace))
        {
            return Err(err(
                w,
                "a map file name is at most 12 characters, no spaces",
            ));
        }
        let room_type = match opt::<String>(t, w, "room_type")? {
            None => None,
            Some(s) => Some(
                by_name(RoomType::ALL, &s)
                    .ok_or_else(|| err(w, format!("unknown room type `{s}`")))?,
            ),
        };
        let ganghouse = match opt::<String>(t, w, "ganghouse")? {
            None => None,
            Some(s) => Some(
                by_name(GangHouse::ALL, &s)
                    .ok_or_else(|| err(w, format!("unknown gang house `{s}`")))?,
            ),
        };
        let flags = match opt::<Table>(t, w, "flags")? {
            None => None,
            Some(list) => {
                let mut f = RoomFlags::empty();
                for name in list.sequence_values::<String>() {
                    let name = name?;
                    let key = name.to_ascii_lowercase().replace('_', "");
                    let Some((_, bit)) = ROOM_FLAGS.iter().find(|(n, _)| *n == key) else {
                        return Err(err(w, format!("unknown room flag `{name}`")));
                    };
                    f |= *bit;
                }
                Some(f)
            }
        };
        let not_negative = |key: &str, v: Option<i16>| -> mlua::Result<Option<i16>> {
            if v.is_some_and(|v| v < 0) {
                return Err(err(w, format!("{key} is 0 or more")));
            }
            Ok(v)
        };
        let minlevel = not_negative("minlevel", opt(t, w, "minlevel")?)?;
        let maxlevel = not_negative("maxlevel", opt(t, w, "maxlevel")?)?;
        let regendelay = not_negative("regendelay", opt(t, w, "regendelay")?)?;
        let areamax = not_negative("areamax", opt(t, w, "areamax")?)?;
        let maxmonsters: Option<u8> = opt(t, w, "maxmonsters")?;
        if maxmonsters.is_some_and(|m| usize::from(m) > silvermere_types::NROOMMONS) {
            return Err(err(
                w,
                format!("maxmonsters is at most {}", silvermere_types::NROOMMONS),
            ));
        }
        let monster = |key: &str| -> mlua::Result<Option<i32>> {
            let v: Option<i32> = opt(t, w, key)?;
            if let Some(n) = v
                && n != 0
                && !self.0.borrow().stock.has_monster(i64::from(n))
                && !self.named_number(Kind::Monster, i64::from(n))
            {
                return Err(err(w, format!("{key} = {n}: no such monster")));
            }
            Ok(v)
        };
        let genmonster = monster("genmonster")?;
        let specmon = monster("specmon")?;
        let room_ref = |key: &str| -> mlua::Result<Option<u32>> {
            let v: Option<u32> = opt(t, w, key)?;
            if let Some(n) = v
                && n != 0
                && !has_room(n)
            {
                return Err(err(w, format!("{key} = {n}: map {map} has no room {n}")));
            }
            Ok(v)
        };
        let ctlroom = room_ref("ctlroom")?;
        let deathroom = room_ref("deathroom")?;
        let huproom = room_ref("huproom")?;
        let placed = match opt::<Table>(t, w, "placed")? {
            None => None,
            Some(list) => {
                let items: Vec<i32> = list.sequence_values::<i32>().collect::<mlua::Result<_>>()?;
                if items.len() > silvermere_types::NPLACED {
                    return Err(err(
                        w,
                        format!("at most {} placed items", silvermere_types::NPLACED),
                    ));
                }
                for &n in &items {
                    let n = i64::from(n);
                    if !self.0.borrow().stock.has(Kind::Item, n)
                        && !self.defined_number(Kind::Item, n)
                    {
                        return Err(err(w, format!("placed item {n}: no such item")));
                    }
                }
                Some(items)
            }
        };
        let def = RoomDef {
            map,
            room,
            new,
            exits,
            name,
            desc,
            mapfile,
            room_type,
            flags,
            light: opt(t, w, "light")?,
            shopnum: self.reference(t, w, "shopnum", Kind::Shop)?,
            ganghouse,
            mongroup: opt(t, w, "mongroup")?,
            minlevel,
            maxlevel,
            genmonster,
            specmon,
            maxmonsters,
            regendelay,
            areamax,
            ctlroom,
            roomspell: self.reference(t, w, "roomspell", Kind::Spell)?,
            picktrap: self.reference(t, w, "picktrap", Kind::Spell)?,
            cmdtext: self.reference(t, w, "cmdtext", Kind::Text)?,
            protmsg: self.reference(t, w, "protmsg", Kind::Text)?,
            deathroom,
            huproom,
            placed,
        };
        self.0.borrow_mut().defs.rooms.push(def);
        Ok(())
    }

    /// A room definition's `exits`: `{ west = 'name' or { map = m, room = r } or false }`, or
    /// `{ to = 'name' or { map = m, room = r }, type = 'door', ... }` for an exit of a type.
    fn exits(&self, t: &Table, w: &str) -> mlua::Result<Vec<(usize, ExitDef)>> {
        let Some(list) = opt::<Table>(t, w, "exits")? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for pair in list.pairs::<Value, Value>() {
            let (k, v) = pair?;
            let dir = match &k {
                Value::String(s) => s.to_string_lossy().to_ascii_lowercase(),
                _ => String::new(),
            };
            let Some(&(name, _, slot)) = EXIT_DIRECTIONS
                .iter()
                .find(|(long, short, _)| *long == dir || *short == dir)
            else {
                return Err(err(
                    w,
                    format!(
                        "`exits` takes the directions ({})",
                        EXIT_DIRECTIONS.map(|d| d.0).join(", ")
                    ),
                ));
            };
            let exit = match v {
                Value::Table(k) if k.contains_key("to")? || k.contains_key("type")? => {
                    let at = format!("{w} exits.{name}");
                    let Some(to) = opt::<Value>(&k, &at, "to")? else {
                        return Err(err(&at, "give `to`, the room it leads to"));
                    };
                    let params = self.exit_params(&k, &at)?;
                    ExitDef {
                        to: self.exit_to(to, &at)?,
                        params,
                        // only a hidden exit takes it: `exit_params` refuses it on another
                        search_bonus: ranged(&k, &at, "search_bonus", -100, 100, 0)?,
                    }
                }
                v => ExitDef::plain(self.exit_to(v, &format!("{w} exits.{name}"))?),
            };
            if out.iter().any(|(s, _)| *s == slot) {
                return Err(err(w, format!("exits.{name} is given twice")));
            }
            out.push((slot, exit));
        }
        out.sort_by_key(|(s, _)| *s);
        Ok(out)
    }

    /// Where an exit leads: a room's name, `{ map = m, room = r }`, or `false` for none. `at`
    /// is `room exits.west`; its errors read `sm.define.room exits.west is ...`.
    fn exit_to(&self, v: Value, at: &str) -> mlua::Result<ExitTo> {
        let err = |at: &str, problem: &str| {
            let (what, exit) = at.split_once(' ').unwrap_or((at, ""));
            let sep = if problem.starts_with(':') { "" } else { " " };
            mlua::Error::runtime(format!("sm.define.{what}: {exit}{sep}{problem}"))
        };
        Ok(match v {
            Value::Boolean(false) => ExitTo::Clear,
            Value::String(s) => {
                let st = self.0.borrow();
                ExitTo::Named(scoped(st.pack.as_deref(), &s.to_str()?))
            }
            Value::Table(k) => match (opt::<u32>(&k, at, "map")?, opt::<u32>(&k, at, "room")?) {
                (Some(map), Some(room)) if map > 0 && room > 0 => ExitTo::Room { map, room },
                _ => return Err(err(at, ": give { map = m, room = r }")),
            },
            _ => {
                return Err(err(at, "is a room's name, { map = m, room = r }, or false"));
            }
        })
    }

    /// A typed exit's `type` and settings (`EXIT_TYPES`). A setting left out is 0, as in a
    /// stock record: open, armed, none. Messages, items, spells and classes must exist.
    fn exit_params(&self, k: &Table, at: &str) -> mlua::Result<Option<ExitParams>> {
        let Some(kind) = opt::<String>(k, at, "type")? else {
            return Ok(None);
        };
        let kind = kind.to_ascii_lowercase();
        let kind = if kind == "remote_action" {
            "remote".to_string()
        } else {
            kind
        };
        let Some(&(_, takes)) = EXIT_TYPES.iter().find(|(n, _)| *n == kind) else {
            return Err(err(
                at,
                format!(
                    "no exit type `{kind}`; the types are {}",
                    EXIT_TYPES.map(|t| t.0).join(", ")
                ),
            ));
        };
        for pair in k.pairs::<Value, Value>() {
            let (key, _) = pair?;
            let key = match &key {
                Value::String(s) => s.to_string_lossy(),
                _ => String::new(),
            };
            if key != "to" && key != "type" && !takes.contains(&key.as_str()) {
                let has = if takes.is_empty() {
                    "no settings".to_string()
                } else {
                    takes.join(", ")
                };
                return Err(err(at, format!("a {kind} exit takes {has}, not `{key}`")));
            }
        }
        let msg = |key: &str| -> mlua::Result<MessageNo> {
            Ok(MessageNo(self.monster_ref(k, at, key, Kind::Message)?))
        };
        let item = |key: &str| -> mlua::Result<ItemNo> {
            Ok(ItemNo(self.monster_ref(k, at, key, Kind::Item)?))
        };
        let spell = |key: &str| -> mlua::Result<i32> { self.monster_ref(k, at, key, Kind::Spell) };
        let need = |key: &str| -> mlua::Result<()> {
            if k.contains_key(key)? {
                Ok(())
            } else {
                Err(err(at, format!("a {kind} exit needs `{key}`")))
            }
        };
        let named = |key: &str, names: &[&str]| -> mlua::Result<Option<usize>> {
            let Some(v) = opt::<String>(k, at, key)? else {
                return Ok(None);
            };
            names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(&v))
                .map(Some)
                .ok_or_else(|| err(at, format!("`{key}` is {}, not `{v}`", names.join(", "))))
        };
        let lock = || -> mlua::Result<Lock> {
            Ok(named("lock", &LOCKS.map(|l| l.0))?.map_or(Lock::Open, |i| LOCKS[i].1))
        };
        let trap_state = || -> mlua::Result<TrapState> {
            Ok(named("state", &TRAP_STATES.map(|t| t.0))?
                .map_or(TrapState::Armed, |i| TRAP_STATES[i].1))
        };
        let i16s = |key: &str| ranged::<i16>(k, at, key, i16::MIN.into(), i16::MAX.into(), 0);
        let i32s = |key: &str| ranged::<i32>(k, at, key, i32::MIN.into(), i32::MAX.into(), 0);
        let door = || -> mlua::Result<DoorExit> {
            Ok(DoorExit {
                lock: lock()?,
                bonus: i16s("bonus")?,
                open_steps: i32s("open_steps")?,
                key: item("key")?,
            })
        };
        let class_or_race = |class: bool| -> mlua::Result<ClassOrRaceExit> {
            if class {
                Ok(ClassOrRaceExit {
                    only: self.monster_ref(k, at, "only", Kind::Class)? as u32,
                    barred: self.monster_ref(k, at, "barred", Kind::Class)? as i16,
                })
            } else {
                Ok(ClassOrRaceExit {
                    only: ranged(k, at, "only", 0, i16::MAX.into(), 0)?,
                    barred: ranged(k, at, "barred", 0, i16::MAX.into(), 0)?,
                })
            }
        };
        Ok(Some(match kind.as_str() {
            "normal" => ExitParams::Normal,
            "spell" => ExitParams::Spell,
            "ticket" => ExitParams::Ticket,
            "user_count" => ExitParams::UserCount,
            "block_guard" => ExitParams::BlockGuard,
            "delay" => ExitParams::Delay,
            "map_change" => ExitParams::MapChange {
                map: silvermere_types::ids::MapId(0),
            },
            "key" => {
                need("key")?;
                ExitParams::Key(KeyExit {
                    key: item("key")?,
                    lock: lock()?,
                    pick_bonus: i32s("pick_bonus")?,
                    open_steps: i32s("open_steps")?,
                })
            }
            "item" => {
                need("item")?;
                ExitParams::Item(ItemExit {
                    item: item("item")?,
                    refused: msg("refused")?,
                    message: msg("message")?,
                })
            }
            "toll" => ExitParams::Toll {
                gold: ranged(k, at, "gold", 0, u32::MAX.into(), 0)?,
            },
            "action" => ExitParams::Action {
                message: msg("message")?,
            },
            "hidden" => {
                let blocks: u32 = ranged(k, at, "blocks", 0, 10, 0)?;
                let any_order = opt::<bool>(k, at, "any_order")?.unwrap_or(false);
                if any_order && blocks == 0 {
                    return Err(err(at, "`any_order` is for an exit with `blocks`"));
                }
                let mut flags = ExitFlags::from_bits_retain(
                    ((1u32 << blocks) - 1) * ExitFlags::BLOCKED1.bits(),
                );
                if opt::<bool>(k, at, "search")?.unwrap_or(false) {
                    flags |= ExitFlags::NEEDSEARCH;
                }
                let blocks = blocks as i16;
                ExitParams::Hidden(HiddenExit {
                    flags,
                    blocks: if any_order { -blocks } else { blocks },
                    opened: msg("opened")?,
                    name: msg("name")?,
                })
            }
            "door" => ExitParams::Door(door()?),
            "gate" => ExitParams::Gate(door()?),
            "trap" => ExitParams::Trap(TrapExit {
                damage: ranged(k, at, "damage", 0, u32::MAX.into(), 0)?,
                state: trap_state()?,
                message: msg("message")?,
                disarm_failed: msg("disarm_failed")?,
            }),
            "text" => {
                need("words")?;
                ExitParams::Text(TextExit {
                    words: msg("words")?,
                    message: msg("message")?,
                })
            }
            "remote" => {
                need("words")?;
                need("exit")?;
                let dirs = EXIT_DIRECTIONS.map(|d| d.0);
                let exit = named("exit", &dirs)?.unwrap_or(0);
                let action: i16 = ranged(k, at, "action", 0, 10, 0)?;
                ExitParams::Remote(RemoteExit {
                    words: msg("words")?,
                    code: action * 10 + EXIT_DIRECTIONS[exit].2 as i16,
                    message: msg("message")?,
                    item: item("item")?,
                })
            }
            "class" => ExitParams::Class(class_or_race(true)?),
            "race" => ExitParams::Race(class_or_race(false)?),
            "level" => ExitParams::Level(LevelExit {
                min: ranged(k, at, "min", 0, i16::MAX.into(), 0)?,
                max: ranged(k, at, "max", 0, i16::MAX.into(), 0)?,
            }),
            "alignment" => ExitParams::Alignment(AlignmentExit {
                // kept as the stored word, read back signed (`AlignmentExit::min_evil`)
                min: u32::from(i16s("min")? as u16),
                max: i16s("max")?,
            }),
            "timed" => ExitParams::Timed(TimedExit {
                message: msg("message")?,
                steps: ranged(k, at, "steps", 0, i16::MAX.into(), 0)?,
                state: match named("state", &["open", "closed"])? {
                    Some(1) => Lock::Locked,
                    _ => Lock::Open,
                },
            }),
            "cast" => ExitParams::Cast(CastExit {
                spell: spell("spell")?,
                after: spell("after")?,
                message: msg("message")?,
                look: msg("look")?,
            }),
            "ability" => {
                need("ability")?;
                let name: String = opt(k, at, "ability")?.unwrap_or_default();
                let a = by_name(Ability::ALL, &name)
                    .filter(|&a| a != Ability::None)
                    .ok_or_else(|| err(at, format!("unknown ability `{name}`")))?;
                ExitParams::Ability(AbilityExit {
                    ability: u32::from(a.code()),
                    min: i16s("min")?,
                    max: ranged(k, at, "max", 0, i32::MAX.into(), 0)?,
                    refused: msg("refused")?,
                })
            }
            "spell_trap" => {
                need("spell")?;
                ExitParams::SpellTrap(SpellTrapExit {
                    spell: spell("spell")?,
                    state: trap_state()?,
                    disarmed: msg("disarmed")?,
                    message: msg("message")?,
                })
            }
            _ => unreachable!("every name in EXIT_TYPES has a case"),
        }))
    }

    fn text(&self, t: &Table) -> mlua::Result<()> {
        let w = "text";
        let replace: Option<i64> = opt(t, w, "replace")?;
        let target = match replace {
            Some(n) => {
                if !self.0.borrow().stock.has(Kind::Text, n) {
                    return Err(err(
                        w,
                        format!("replace = {n}: the world has no text block {n}"),
                    ));
                }
                Target::Change(n)
            }
            None => self.target(t, Kind::Text, w)?,
        };
        let text: String = opt(t, w, "text")?.ok_or_else(|| err(w, "`text` is required"))?;
        if text.lines().any(|l| l.len() >= TEXT_PART) {
            return Err(err(w, format!("a line is at most {} bytes", TEXT_PART - 1)));
        }
        let def = TextDef {
            target,
            text,
            link: opt(t, w, "link")?.unwrap_or(0),
        };
        self.0.borrow_mut().defs.texts.push(def);
        Ok(())
    }

    fn message(&self, t: &Table) -> mlua::Result<()> {
        let w = "message";
        let target = self.target(t, Kind::Message, w)?;
        let lines = text_lines(t, w, "texts", 3)?.ok_or_else(|| err(w, "`texts` is required"))?;
        let mut texts: [String; 3] = Default::default();
        for (slot, l) in texts.iter_mut().zip(lines) {
            *slot = l;
        }
        self.0
            .borrow_mut()
            .defs
            .messages
            .push(MessageDef { target, texts });
        Ok(())
    }

    fn help(&self, t: &Table) -> mlua::Result<()> {
        let w = "help";
        let words: String = opt(t, w, "words")?.ok_or_else(|| err(w, "`words` is required"))?;
        let text: String = opt(t, w, "text")?.ok_or_else(|| err(w, "`text` is required"))?;
        if words.trim().is_empty() {
            return Err(err(w, "`words` is empty"));
        }
        self.0.borrow_mut().defs.help.push(HelpDef { words, text });
        Ok(())
    }

    /// The definitions and the lock after the scripts loaded, or every name used through
    /// `sm.id` that no definition defines.
    pub fn finish(&self) -> Result<(Definitions, IdLock), Vec<String>> {
        let st = self.0.borrow();
        let missing: Vec<String> = st
            .named
            .iter()
            // a map is defined by naming it: its rooms are what scripts define
            .filter(|(k, n)| {
                *k != Kind::Map && !st.defined.contains(&(*k, n.clone())) && !n.ends_with("_titles")
            })
            .map(|(k, n)| format!("sm.id.{k}(\"{n}\") names a {k} no script defines"))
            .collect();
        if !missing.is_empty() {
            return Err(missing);
        }
        let mut defs = st.defs.clone();
        let new_rooms: HashSet<(u32, u32)> = defs
            .rooms
            .iter()
            .filter(|r| r.new)
            .map(|r| (r.map, r.room))
            .collect();
        let mut problems = Vec::new();
        for r in &mut defs.rooms {
            for (slot, exit) in &mut r.exits {
                let dir = EXIT_DIRECTIONS[*slot].0;
                let here = format!("room {}/{} exits.{dir}", r.map, r.room);
                let to = &mut exit.to;
                if let ExitTo::Named(name) = to {
                    if !st.defined.contains(&(Kind::Room, name.clone())) {
                        problems.push(format!("{here}: no script defines a room `{name}`"));
                        continue;
                    }
                    match st.lock.get(Kind::Room, name) {
                        Some(n) => {
                            let (map, room) = crate::ids::room_key(n);
                            *to = ExitTo::Room { map, room };
                        }
                        None => problems.push(format!("{here}: `{name}` has no room number")),
                    }
                } else if let ExitTo::Room { map, room } = *to
                    && !st.stock.has_room(map, room)
                    && !new_rooms.contains(&(map, room))
                {
                    problems.push(format!("{here}: there's no room {map}/{room}"));
                }
                // a typed exit stays on its map; a map change leaves it
                if let (ExitTo::Room { map, .. }, Some(p)) = (&exit.to, exit.params) {
                    let leaves = *map != r.map;
                    match p {
                        ExitParams::MapChange { .. } if !leaves => {
                            problems.push(format!("{here}: a map_change exit leads to another map"))
                        }
                        ExitParams::MapChange { .. } => {}
                        _ if leaves => problems.push(format!(
                            "{here}: only a plain or map_change exit leads to another map"
                        )),
                        _ => {}
                    }
                }
            }
        }
        if problems.is_empty() {
            Ok((defs, st.lock.clone()))
        } else {
            Err(problems)
        }
    }
}

/// A titles block's text from `{ { from = 1, title = "Novice" }, ... }`: one line per level
/// 1..=110, each the title of the last rank at or below it.
fn titles_text(ranks: &Table) -> mlua::Result<String> {
    let w = "class";
    let mut list: Vec<(u16, String)> = Vec::new();
    for r in ranks.sequence_values::<Table>() {
        let r = r?;
        let from: u16 = r
            .get("from")
            .map_err(|_| err(w, "a rank is { from = level, title = \"...\" }"))?;
        let title: String = r
            .get("title")
            .map_err(|_| err(w, "a rank is { from = level, title = \"...\" }"))?;
        if title.trim().is_empty() || title.contains('\n') {
            return Err(err(w, "a rank needs a one-line title"));
        }
        list.push((from, title.trim().to_string()));
    }
    match list.first() {
        None => return Err(err(w, "titles with no ranks")),
        Some((f, _)) if *f != 1 => return Err(err(w, "the first rank starts at level 1")),
        _ => {}
    }
    if list.windows(2).any(|p| p[1].0 <= p[0].0) {
        return Err(err(w, "ranks go up in level"));
    }
    let mut lines = Vec::with_capacity(usize::from(TITLE_LEVELS));
    for level in 1..=TITLE_LEVELS {
        let (_, t) = list
            .iter()
            .rev()
            .find(|(f, _)| *f <= level)
            .expect("rank 1 exists");
        lines.push(t.clone());
    }
    Ok(lines.join("\n") + "\n")
}

/// Puts `text` into block parts of at most [`TEXT_PART`] bytes, each ending a line.
pub fn text_parts(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    for line in text.split_inclusive('\n') {
        let cur = parts.last_mut().expect("one part");
        if !cur.is_empty() && cur.len() + line.len() > TEXT_PART {
            parts.push(String::new());
        }
        parts.last_mut().expect("one part").push_str(line);
    }
    parts
}

/// The world's records a definition can be applied to.
pub struct WorldRecords<'a> {
    pub classes: &'a mut Vec<Class>,
    pub items: &'a mut Vec<Item>,
    pub shops: &'a mut Vec<Shop>,
    pub spells: &'a mut Vec<Spell>,
    pub text_blocks: &'a mut Vec<TextBlock>,
    pub messages: &'a mut Vec<Message>,
    pub rooms: &'a mut Vec<Room>,
    pub monsters: &'a mut Vec<KnownMonster>,
}

impl Definitions {
    /// Builds and puts every defined record into `w`; every problem is listed.
    /// The `search_bonus` of each defined hidden exit that has one, by room and exit slot.
    pub fn exit_search_bonuses(&self) -> BTreeMap<(RoomKey, u8), i16> {
        self.rooms
            .iter()
            .flat_map(|r| {
                r.exits
                    .iter()
                    .filter(|(_, e)| e.search_bonus != 0)
                    .map(move |(slot, e)| {
                        ((RoomKey::new(r.map, r.room), *slot as u8), e.search_bonus)
                    })
            })
            .collect()
    }

    pub fn apply(&self, w: WorldRecords<'_>) -> Result<(), Vec<String>> {
        let mut problems = Vec::new();
        for m in &self.messages {
            let rec = Message {
                number: MessageNo(m.target.number() as i32),
                msgs: m.texts.clone(),
            };
            replace_or_push(w.messages, rec, |x| x.number);
        }
        for t in &self.texts {
            put_text(w.text_blocks, t.target.number(), t.link, &t.text);
        }
        for c in &self.classes {
            let n = c.target.number();
            if let Some((block, text)) = &c.titles {
                put_text(w.text_blocks, *block, 0, text);
            }
            let mut rec = match &c.target {
                Target::Change(_) => match w.classes.iter().find(|x| i64::from(x.number.0) == n) {
                    Some(x) => x.clone(),
                    None => {
                        problems.push(format!("class {n}: not in the world"));
                        continue;
                    }
                },
                Target::New(_) => Class {
                    number: ClassNo(n as u16),
                    name: String::new(),
                    basehp: 0,
                    hplevel: 0,
                    exp: 0,
                    attmult: 0,
                    maxenergy: 0,
                    restored: 0,
                    abilities: [(Ability::None, 0); silvermere_types::NRECABILS],
                    magery: Magery::None,
                    magelvl: 0,
                    weapon: WeaponClass::ALL[0],
                    armour: ArmourType::ALL[0],
                    combat: 0,
                    titles: TextBlockNo(0),
                },
            };
            if let Some(name) = &c.name {
                rec.name = name.clone();
            }
            if let Some((lo, hi)) = c.hp {
                rec.basehp = lo;
                rec.hplevel = hi - lo;
            }
            if let Some(e) = c.exp {
                rec.exp = e - 100;
            }
            if let Some((m, l)) = c.magic {
                rec.magery = m;
                rec.magelvl = l;
            }
            if let Some(f) = c.fighting {
                rec.combat = f + 2;
            }
            if let Some(wc) = c.weapons {
                rec.weapon = wc;
            }
            if let Some(a) = c.armour {
                rec.armour = a;
            }
            if let Some((block, _)) = &c.titles {
                rec.titles = TextBlockNo(*block as i32);
            }
            if let Err(e) = set_abilities(&mut rec.abilities, &c.abilities) {
                problems.push(format!("class {n}: {e}"));
            }
            replace_or_push(w.classes, rec, |x| x.number);
        }
        // items copied from items defined earlier in the list see those
        for i in &self.items {
            let n = i.target.number();
            let base_number = match &i.target {
                Target::Change(c) => *c,
                Target::New(_) => i.like.unwrap_or(0),
            };
            let Some(mut rec) = w
                .items
                .iter()
                .find(|x| i64::from(x.number.0) == base_number)
                .cloned()
            else {
                problems.push(format!(
                    "item {n}: the item it starts from ({base_number}) is not in the world"
                ));
                continue;
            };
            rec.number = ItemNo(n as i32);
            if let Some(v) = &i.name {
                rec.name = v.clone();
            }
            if let Some(lines) = &i.desc {
                let mut d: [String; 6] = Default::default();
                for (slot, l) in d.iter_mut().zip(lines) {
                    *slot = l.clone();
                }
                rec.desc = d;
            }
            if let Some(v) = i.cost {
                rec.cost = v;
            }
            if let Some(v) = i.currency {
                rec.currency = v;
            }
            if let Some(v) = i.weapon_type {
                rec.wpntype = v;
            }
            macro_rules! set {
                ($($f:ident => $r:ident),*) => { $( if let Some(v) = i.$f { rec.$r = v; } )* };
            }
            set!(mindmg => mindmg, maxdmg => maxdmg, speed => speed, accuracy => accuracy,
                 strreq => strreq, weight => weight, limit => limit, ac => ac, dr => dr);
            if let Some(list) = &i.classes {
                for (k, slot) in rec.classes.iter_mut().enumerate() {
                    *slot = ClassNo(list.get(k).map_or(0, |&c| c as u16));
                }
            }
            if let Err(e) = set_abilities(&mut rec.abilities, &i.abilities) {
                problems.push(format!("item {n}: {e}"));
            }
            replace_or_push(w.items, rec, |x| x.number);
        }
        for s in &self.shops {
            let n = s.target.number();
            let base_number = match &s.target {
                Target::Change(c) => *c,
                Target::New(_) => s.like.unwrap_or(0),
            };
            let Some(mut rec) = w
                .shops
                .iter()
                .find(|x| i64::from(x.number.0) == base_number)
                .cloned()
            else {
                problems.push(format!(
                    "shop {n}: the shop it starts from ({base_number}) is not in the world"
                ));
                continue;
            };
            rec.number = ShopNo(n as i32);
            if let Some(v) = &s.name {
                rec.name = v.clone();
            }
            if let Target::New(_) = s.target {
                for slot in rec.stock.iter_mut() {
                    *slot = ShopSlot {
                        item: ItemNo(0),
                        maxqty: 0,
                        qty: 0,
                        regentime: 0,
                        regennum: 0,
                        regenpct: 0,
                    };
                }
            }
            for &item in &s.items {
                if !w.items.iter().any(|x| i64::from(x.number.0) == item) {
                    problems.push(format!("shop {n}: item {item} is not in the world"));
                    continue;
                }
                if rec.stock.iter().any(|x| i64::from(x.item.0) == item) {
                    continue;
                }
                match rec.stock.iter_mut().find(|x| x.item.0 == 0) {
                    Some(slot) => {
                        *slot = ShopSlot {
                            item: ItemNo(item as i32),
                            maxqty: 1,
                            qty: 1,
                            regentime: 0,
                            regennum: 1,
                            regenpct: 100,
                        };
                    }
                    None => problems.push(format!("shop {n}: no free slot for item {item}")),
                }
            }
            replace_or_push(w.shops, rec, |x| x.number);
        }
        // spells copied from spells defined earlier in the list see those
        for d in &self.spells {
            let n = d.target.number();
            let base_number = match &d.target {
                Target::Change(c) => *c,
                Target::New(_) => d.like.unwrap_or(0),
            };
            let Some(mut rec) = w
                .spells
                .iter()
                .find(|x| i64::from(x.number.0) == base_number)
                .cloned()
            else {
                problems.push(format!(
                    "spell {n}: the spell it starts from ({base_number}) is not in the world"
                ));
                continue;
            };
            rec.number = SpellNo(n as i16);
            if let Some(v) = &d.name {
                rec.name = v.clone();
            }
            if let Some(v) = &d.short {
                rec.shortnm = v.clone();
            }
            if let Some(lines) = &d.desc {
                let mut out: [String; 2] = Default::default();
                for (slot, l) in out.iter_mut().zip(lines) {
                    *slot = l.clone();
                }
                rec.descs = out;
            }
            macro_rules! set {
                ($($f:ident),*) => { $( if let Some(v) = d.$f { rec.$f = v; } )* };
            }
            set!(
                level, mana, energy, diff, duration, minval, maxval, levelcap, magelvl
            );
            if let Some(m) = d.magery {
                rec.magery = m;
            }
            if let Some(m) = d.msgnum {
                rec.msgnum = MessageNo(m as i32);
            }
            if let Some(list) = &d.abilities {
                rec.abilities = [(Ability::None, 0); silvermere_types::NRECABILS];
                if let Err(e) = set_abilities(&mut rec.abilities, list) {
                    problems.push(format!("spell {n}: {e}"));
                }
            }
            replace_or_push(w.spells, rec, |x| x.number);
        }
        for m in &self.monsters {
            let n = m.number;
            if w.monsters.iter().any(|x| i64::from(x.number.0) == n) {
                problems.push(format!("monster {n}: the world has it already"));
                continue;
            }
            for (key, item) in [("weapon", m.weapon), ("wornitem", m.wornitem)] {
                if item != 0 && !w.items.iter().any(|x| x.number.0 == item) {
                    problems.push(format!("monster {n}: {key} {item} is not in the world"));
                }
            }
            let mut rec = blank_monster(MonsterNo(n as i32));
            let mut desc: [String; 4] = Default::default();
            for (slot, l) in desc.iter_mut().zip(&m.desc) {
                slot.clone_from(l);
            }
            rec.name.clone_from(&m.name);
            rec.desc = desc;
            rec.gender = m.gender;
            rec.alignment = m.alignment;
            rec.level = m.level;
            rec.exp = m.exp;
            rec.maxhp = m.maxhp;
            rec.hpregen = m.hpregen;
            rec.energy = m.energy;
            rec.ac = m.ac;
            rec.dr = m.dr;
            rec.magicres = m.magicres;
            rec.bsdefense = m.bsdefense;
            rec.followpct = m.followpct;
            rec.charmlvl = m.charmlvl;
            rec.charmres = m.charmres;
            rec.undead = u8::from(m.undead);
            rec.maxalive = m.maxalive;
            rec.regenhrs = m.regenhrs;
            rec.montype = m.montype;
            rec.genindex = m.genindex;
            rec.weapon = ItemNo(m.weapon);
            rec.wornitem = ItemNo(m.wornitem);
            for (slot, &(item, uses, pct)) in rec.items.iter_mut().zip(&m.items) {
                if !w.items.iter().any(|x| x.number.0 == item) {
                    problems.push(format!("monster {n}: item {item} is not in the world"));
                }
                *slot = MonsterItem {
                    item: ItemNo(item),
                    uses,
                    pct,
                };
            }
            rec.cash = m.cash;
            rec.arrivemsg = MessageNo(m.arrivemsg);
            rec.deathmsg = MessageNo(m.deathmsg);
            rec.talktext = TextBlockNo(m.talktext);
            rec.namelist = m.namelist;
            // the game picks an attack by cumulative percent: each slot holds the running total
            let mut upto = 0u8;
            for (slot, a) in rec.attacks.iter_mut().zip(&m.attacks) {
                upto += a.pct;
                *slot = MonsterAttack {
                    kind: MonsterAttackType::Normal,
                    accuracy: a.accuracy,
                    pct: upto,
                    min: a.min,
                    max: a.max,
                    hitmsg: MessageNo(a.hitmsg),
                    defmsg: MessageNo(a.defmsg),
                    missmsg: MessageNo(a.missmsg),
                    energy: a.energy,
                    hitspell: SpellNo(0),
                };
            }
            if let Err(e) = set_abilities(&mut rec.abilities, &m.abilities) {
                problems.push(format!("monster {n}: {e}"));
            }
            w.monsters.push(rec);
        }
        for r in self.rooms.iter().filter(|r| r.new) {
            let key = RoomKey::new(r.map, r.room);
            if w.rooms.iter().any(|x| x.key == key) {
                problems.push(format!(
                    "room {}/{}: the world has it already",
                    r.map, r.room
                ));
                continue;
            }
            w.rooms.push(Room::blank(key));
        }
        for r in &self.rooms {
            let key = RoomKey::new(r.map, r.room);
            let Some(rec) = w.rooms.iter_mut().find(|x| x.key == key) else {
                problems.push(format!("room {}/{}: not in the world", r.map, r.room));
                continue;
            };
            apply_room(rec, r);
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }
}

/// A monster record with nothing in it: no armour, attacks, items, spells or texts.
pub fn blank_monster(number: MonsterNo) -> KnownMonster {
    let attack = MonsterAttack {
        kind: MonsterAttackType::None,
        accuracy: 0,
        pct: 0,
        min: 0,
        max: 0,
        hitmsg: MessageNo(0),
        defmsg: MessageNo(0),
        missmsg: MessageNo(0),
        energy: 0,
        hitspell: SpellNo(0),
    };
    KnownMonster {
        number,
        name: String::new(),
        montype: MonsterType::Lair,
        level: 1,
        genindex: 0,
        wornitem: ItemNo(0),
        weapon: ItemNo(0),
        dr: 0,
        ac: 0,
        group: 0,
        followpct: 0,
        magicres: 0,
        bsdefense: 0,
        exp: 0,
        maxhp: 1,
        energy: 1000,
        hpregen: 0,
        abilities: [(Ability::None, 0); silvermere_types::NRECABILS],
        maxalive: 0,
        curalive: 0,
        grouprole: GroupRole::Solo,
        maxfollow: 0,
        undead: 0,
        alignment: Alignment::Neutral,
        regenhrs: 0,
        killed_at: 0,
        arrivemsg: MessageNo(0),
        deathmsg: MessageNo(0),
        items: [MonsterItem {
            item: ItemNo(0),
            uses: 0,
            pct: 0,
        }; silvermere_types::NMONITEMS],
        cash: Coins::default(),
        talktext: TextBlockNo(0),
        charmlvl: 0,
        namelist: 0,
        attacks: [attack; silvermere_types::NMONATTACKS],
        randtext: TextBlockNo(0),
        charmres: 0,
        deathspell: SpellNo(0),
        createspell: SpellNo(0),
        spells: [MonsterSpell {
            spell: SpellNo(0),
            pct: 0,
            level: 0,
        }; silvermere_types::NMONSPELLS],
        desc: Default::default(),
        gender: Gender::It,
    }
}

/// Puts a room change's fields into the room record.
fn apply_room(rec: &mut Room, r: &RoomDef) {
    if let Some(v) = &r.name {
        rec.name = v.clone();
    }
    if let Some(lines) = &r.desc {
        let mut d: [String; 7] = Default::default();
        for (slot, l) in d.iter_mut().zip(lines) {
            *slot = l.clone();
        }
        rec.desc = d;
    }
    if let Some(v) = &r.mapfile {
        rec.mapfile = v.clone();
    }
    if let Some(v) = r.room_type {
        rec.room_type = v;
    }
    if let Some(f) = r.flags {
        rec.flags = (rec.flags & GAME_ROOM_FLAGS) | f;
    }
    macro_rules! set {
        ($($f:ident),*) => { $( if let Some(v) = r.$f { rec.$f = v; } )* };
    }
    set!(
        light,
        ganghouse,
        mongroup,
        minlevel,
        maxlevel,
        maxmonsters,
        regendelay,
        areamax,
        picktrap
    );
    if let Some(v) = r.shopnum {
        rec.shopnum = ShopNo(v);
    }
    if let Some(v) = r.genmonster {
        rec.genmonster = MonsterNo(v);
    }
    if let Some(v) = r.specmon {
        rec.specmon = MonsterNo(v);
    }
    if let Some(v) = r.ctlroom {
        rec.ctlroom = RoomId(v);
    }
    if let Some(v) = r.deathroom {
        rec.deathroom = RoomId(v);
    }
    if let Some(v) = r.huproom {
        rec.huproom = RoomId(v);
    }
    if let Some(v) = r.roomspell {
        rec.roomspell = i32::from(v);
    }
    if let Some(v) = r.cmdtext {
        rec.cmdtext = TextBlockNo(v);
    }
    if let Some(v) = r.protmsg {
        rec.protmsg = TextBlockNo(v);
    }
    if let Some(list) = &r.placed {
        for (k, slot) in rec.placed.iter_mut().enumerate() {
            *slot = ItemNo(list.get(k).copied().unwrap_or(0));
        }
    }
    for (slot, exit) in &r.exits {
        rec.exits[*slot] = match (&exit.to, exit.params) {
            (&ExitTo::Room { map, room }, None) if map == rec.key.map.0 => Exit {
                target: RoomId(room),
                ..Exit::NONE
            },
            // to another map: a Map Change exit, which moves the player there
            (&ExitTo::Room { map, room }, None | Some(ExitParams::MapChange { .. })) => Exit {
                target: RoomId(room),
                kind: ExitType::MapChange,
                par1: map,
                ..Exit::NONE
            },
            (&ExitTo::Room { room, .. }, Some(p)) => {
                let mut e = Exit {
                    target: RoomId(room),
                    ..Exit::NONE
                };
                e.set_params(p);
                e
            }
            // the collector names every room before the definitions apply
            (ExitTo::Clear | ExitTo::Named(_), _) => Exit::NONE,
        };
    }
}

fn set_abilities(slots: &mut [(Ability, i16)], add: &[(Ability, i16)]) -> Result<(), String> {
    for &(a, v) in add {
        if let Some(s) = slots.iter_mut().find(|s| s.0 == a) {
            s.1 = v;
        } else if let Some(s) = slots.iter_mut().find(|s| s.0 == Ability::None) {
            *s = (a, v);
        } else {
            return Err("no free ability slot".into());
        }
    }
    Ok(())
}

fn replace_or_push<T, K: PartialEq>(list: &mut Vec<T>, rec: T, key: impl Fn(&T) -> K) {
    let k = key(&rec);
    match list.iter_mut().find(|x| key(x) == k) {
        Some(slot) => *slot = rec,
        None => list.push(rec),
    }
}

fn put_text(blocks: &mut Vec<TextBlock>, number: i64, link: i64, text: &str) {
    let n = TextBlockNo(number as i32);
    blocks.retain(|b| b.number != n);
    for (i, part) in text_parts(text).into_iter().enumerate() {
        blocks.push(TextBlock {
            part: i as i16,
            number: n,
            link: TextBlockNo(if i == 0 { link as i32 } else { 0 }),
            text: part,
        });
    }
}

/// A record's script tags.
pub fn tags_of(defs: &Definitions, kind: Kind, n: i64) -> &[String] {
    defs.tags.get(&(kind, n)).map_or(&[], Vec::as_slice)
}
