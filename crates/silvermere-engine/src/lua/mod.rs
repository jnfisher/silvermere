//! The Lua scripts at run time: the VM on the engine thread, the world API scripts call,
//! and the hooks the engine fires.
//!
//! `bin` hands the world a [`ScriptSetup`] (the script sources and the names `ids.lock`
//! gives); [`start`] builds the VM on the engine thread, runs the scripts' top levels again
//! (their `sm.define` calls are harmless now: the records are already in the world) and
//! keeps the hooks they registered with `sm.on`. [`fire`] calls an event's hooks, each under
//! its tier's budget, lending the world for the length of the call.
//!
//! The VM lives in a thread-local on the engine thread: it can't move between threads, and
//! every engine function reaches the hooks through `&mut World` alone. With no setup (scripts
//! off) [`fire`] returns at once and nothing changes.

mod api;
pub mod combat;
mod commands;
pub mod rooms;
mod stats;

use std::cell::RefCell;
use std::rc::Rc;

use silvermere_rules::rng::SeededRng;
use silvermere_script::mlua::{Function, IntoLuaMulti, Lua, MultiValue, Table, Value};
use silvermere_script::{Budgets, IdLock, Kind, Limits, StockNames, Tier, Vm, load_sources};

pub use commands::{CommandSpec, try_command};
pub use stats::{HookStats, ScriptStats, TRIP_AFTER};

/// Budget stops in a row that switch a script off.
pub const fn stats_trip_after() -> u32 {
    TRIP_AFTER
}

use crate::World;

/// What the engine needs to run the scripts: handed over by `bin` with the world.
#[derive(Debug, Clone, Default)]
pub struct ScriptSetup {
    /// Each script's path and text, in load order.
    pub sources: Vec<(String, String)>,
    /// The memory cap, in bytes.
    pub memory: usize,
    /// Each tier's instruction budget (`[scripts.budgets]`).
    pub budgets: Budgets,
    /// `ids.lock` after the definitions, so `sm.id` gives the same numbers at run time.
    pub lock: IdLock,
}

/// The running scripts.
pub struct Host {
    pub(crate) vm: Vm,
    /// `sm.__hooks`: event name to a list of `{ fn, file }`.
    hooks: Table,
    /// `sm.player`: a player handle from a session id.
    pub(crate) player_ctor: Function,
    /// `sm.monster`: a monster handle from an active monster's number.
    pub(crate) monster_ctor: Function,
    /// `sm.__forget`: drops a session's `sm.session` table.
    forget: Function,
    /// Runs what a blow's hooks handed to `sm.after_blow` ([`run_after_blow`]).
    after_blow: Function,
    /// The scripts' commands, read after they loaded.
    pub(crate) commands: Vec<CommandSpec>,
    /// Runs script command `i` for a player: `(i, player, words, rest)`, true when taken.
    pub(crate) run_command: Function,
    /// `sm.clause` registrations: name to `{ fn, file }`.
    clauses: Table,
    /// `sm.room.on` registrations: event to map to a list of
    /// `{ rooms, room_type, who, fn, file }` ([`rooms`]).
    pub(crate) room_hooks: Table,
    /// Script tags on records (`tags = { "thrown" }` in a definition).
    pub(crate) tags: std::collections::BTreeMap<(Kind, i64), Vec<String>>,
    pub stats: RefCell<ScriptStats>,
}

thread_local! {
    static HOST: RefCell<Option<Rc<Host>>> = const { RefCell::new(None) };
}

/// Switches RNG_guard on (`Some(seed)`: `Some(n)` a seed of its own, `None` one from the OS)
/// or off (`None`). A pack asks for it at load (`sm.rng_guard`); tests call this directly.
/// Without the `rng_guard` feature it's always off.
pub fn rng_guard(world: &mut World, seed: Option<Option<u64>>) {
    set_rng_guard(world, seed);
}

#[cfg(feature = "rng_guard")]
fn set_rng_guard(world: &mut World, seed: Option<Option<u64>>) {
    use silvermere_rng_guard::Guard;
    world.rng_guard = seed.map(|s| match s {
        Some(n) => Guard::seeded(n),
        None => Guard::from_os(),
    });
    if let Some(g) = &world.rng_guard {
        tracing::info!(target: "silvermere::script", seed = g.seed(), "RNG_guard on: scripts draw from their own random stream");
    }
}

#[cfg(not(feature = "rng_guard"))]
fn set_rng_guard(_world: &mut World, _seed: Option<Option<u64>>) {}

/// Whether RNG_guard is on.
pub fn rng_guarded(world: &World) -> bool {
    #[cfg(feature = "rng_guard")]
    return world.rng_guard.is_some();
    #[cfg(not(feature = "rng_guard"))]
    {
        let _ = world;
        false
    }
}

/// Runs `f`, something a script does or caused, with RNG_guard's stream in the server's
/// place when it's on, so the server's stream sees only the stock game's draws. Inside a
/// script's call already, the stream is in place and stays. Without RNG_guard, just `f`.
pub fn with_script_rng<T>(world: &mut World, f: impl FnOnce(&mut World) -> T) -> T {
    #[cfg(feature = "rng_guard")]
    {
        let entered = match world.rng_guard.as_mut() {
            Some(g) => g.enter(&mut world.rng),
            None => false,
        };
        let out = f(world);
        if entered && let Some(g) = world.rng_guard.as_mut() {
            g.leave(&mut world.rng);
        }
        out
    }
    #[cfg(not(feature = "rng_guard"))]
    f(world)
}

/// The running scripts on this thread, if any.
pub fn host() -> Option<Rc<Host>> {
    HOST.with(|h| h.borrow().clone())
}

/// Stops the scripts on this thread (the engine's end; tests).
pub fn stop() {
    HOST.with(|h| *h.borrow_mut() = None);
}

/// The world's stock names, for `sm.stock` at run time.
fn stock_names(world: &World) -> StockNames {
    let mut s = StockNames::default();
    for c in world.classes.values() {
        s.add(Kind::Class, i64::from(c.number.0), &c.name);
    }
    for i in world.items.values() {
        s.add(Kind::Item, i64::from(i.number.0), &i.name);
    }
    for sh in world.shops.values() {
        s.add(Kind::Shop, i64::from(sh.number.0), &sh.name);
    }
    for sp in world.spells.values() {
        s.add(Kind::Spell, i64::from(sp.number.0), &sp.name);
    }
    for (_, t) in world.text_blocks.keys() {
        s.add(Kind::Text, i64::from(t.0), "");
    }
    for m in world.messages.keys() {
        s.add(Kind::Message, i64::from(m.0), "");
    }
    for k in world.rooms.keys() {
        s.add_room(k.map.0, k.room.0);
    }
    for m in world.monsters.values() {
        s.add(Kind::Monster, i64::from(m.number.0), &m.name);
    }
    s
}

/// Runs the scripts of `world.script_setup` for their definitions and puts the defined
/// records into the world, as the start puts them into the snapshot the world is built
/// from. For worlds built by hand (tests); a world read at start has them already.
pub fn define_into_world(world: &mut World) -> Result<(), String> {
    let Some(setup) = world.script_setup.clone() else {
        return Ok(());
    };
    let vm = Vm::new(Limits {
        memory: setup.memory,
        budgets: setup.budgets,
    })
    .map_err(|e| e.to_string())?;
    let collector =
        silvermere_script::define::install(vm.lua(), setup.lock.clone(), stock_names(world))
            .map_err(|e| e.to_string())?;
    let mut rng = SeededRng::new(0);
    load_sources(&vm, &setup.sources, &mut rng).map_err(|e| e.to_string())?;
    let (defs, lock) = collector.finish().map_err(|e| e.join("; "))?;
    // the numbers given now are the ones the scripts see when they run again, as the
    // start's saved lock gives them
    world.script_setup = Some(std::sync::Arc::new(ScriptSetup {
        lock,
        ..(*setup).clone()
    }));
    let mut classes: Vec<_> = world.classes.values().cloned().collect();
    let mut items: Vec<_> = world.items.values().cloned().collect();
    let mut shops: Vec<_> = world.shops.values().cloned().collect();
    let mut spells: Vec<_> = world.spells.values().cloned().collect();
    let mut text_blocks: Vec<_> = world.text_blocks.values().cloned().collect();
    let mut messages: Vec<_> = world.messages.values().cloned().collect();
    let mut rooms: Vec<_> = world.rooms.values().cloned().collect();
    let mut monsters: Vec<_> = world.monsters.values().cloned().collect();
    defs.apply(silvermere_script::WorldRecords {
        classes: &mut classes,
        items: &mut items,
        shops: &mut shops,
        spells: &mut spells,
        text_blocks: &mut text_blocks,
        messages: &mut messages,
        rooms: &mut rooms,
        monsters: &mut monsters,
    })
    .map_err(|e| e.join("; "))?;
    world.monsters = monsters.into_iter().map(|r| (r.number, r)).collect();
    world.script_monsters = defs
        .monsters
        .iter()
        .map(|m| silvermere_types::ids::MonsterNo(m.number as i32))
        .collect();
    world.exit_search_bonus = defs.exit_search_bonuses();
    crate::monsters::quickref::rebuild(world);
    world.classes = classes.into_iter().map(|r| (r.number, r)).collect();
    world.items = items.into_iter().map(|r| (r.number, r)).collect();
    world.shops = shops.into_iter().map(|r| (r.number, r)).collect();
    world.spells = spells.into_iter().map(|r| (r.number, r)).collect();
    world.text_blocks = text_blocks
        .into_iter()
        .map(|r| ((r.part, r.number), r))
        .collect();
    world.messages = messages.into_iter().map(|r| (r.number, r)).collect();
    world.rooms = rooms.into_iter().map(|r| (r.key, r)).collect();
    // a script's new room gets its live record, as the world's own rooms have at load
    for r in world.rooms.values() {
        world
            .room_state
            .entry(r.key)
            .or_insert_with(|| crate::world::RoomState::of(r));
    }
    Ok(())
}

/// Builds the VM from `world.script_setup` on this thread and runs the scripts. With no
/// setup, stops any scripts left on this thread. A script error here is a bug the load at
/// start would have caught; it's returned so the engine can log it.
pub fn start(world: &mut World) -> Result<(), String> {
    stop();
    let Some(setup) = world.script_setup.clone() else {
        return Ok(());
    };
    let vm = Vm::new(Limits {
        memory: setup.memory,
        budgets: setup.budgets,
    })
    .map_err(|e| e.to_string())?;
    let lua = vm.lua();
    // sm.define, sm.id and sm.stock as at start; what they collect now is dropped. The
    // world has the scripts' own rooms now.
    let mut names = stock_names(world);
    names.applied = true;
    let collector = silvermere_script::define::install(lua, setup.lock.clone(), names)
        .map_err(|e| e.to_string())?;
    let prelude: Table = lua
        .load(api::PRELUDE)
        .set_name("=silvermere.prelude")
        .call(vm.op_entry())
        .map_err(|e| e.to_string())?;
    let hooks: Table = prelude.get("hooks").map_err(|e| e.to_string())?;
    let player_ctor: Function = prelude.get("player").map_err(|e| e.to_string())?;
    let monster_ctor: Function = prelude.get("monster").map_err(|e| e.to_string())?;
    let forget: Function = prelude.get("forget").map_err(|e| e.to_string())?;
    let after_blow: Function = prelude.get("run_after_blow").map_err(|e| e.to_string())?;
    let command_list: Table = prelude.get("commands").map_err(|e| e.to_string())?;
    let run_command: Function = prelude.get("run_command").map_err(|e| e.to_string())?;
    let clauses: Table = prelude.get("clauses").map_err(|e| e.to_string())?;
    let room_hooks: Table = prelude.get("room_hooks").map_err(|e| e.to_string())?;
    let room_types: Table = prelude.get("room_types").map_err(|e| e.to_string())?;
    for t in silvermere_types::enums::RoomType::ALL {
        room_types
            .raw_set(format!("{t:?}").to_ascii_lowercase(), true)
            .map_err(|e| e.to_string())?;
    }
    // RNG_guard: the packs learn whether it's built in, and ask for it while they load
    let guard_built: Function = prelude.get("guard_built").map_err(|e| e.to_string())?;
    guard_built
        .call::<()>(cfg!(feature = "rng_guard"))
        .map_err(|e| e.to_string())?;
    // the top levels draw from a fixed seed, as at start
    let mut rng = SeededRng::new(0);
    load_sources(&vm, &setup.sources, &mut rng).map_err(|e| e.to_string())?;
    let guard_asked: Function = prelude.get("guard_asked").map_err(|e| e.to_string())?;
    let asked: Option<Table> = guard_asked.call(()).map_err(|e| e.to_string())?;
    let seed = match &asked {
        Some(t) => Some(t.get::<Option<u64>>("seed").map_err(|e| e.to_string())?),
        None => None,
    };
    set_rng_guard(world, seed);
    // the definitions' records are in the world already; their tags are kept for scripts
    let tags = collector
        .finish()
        .map(|(defs, _)| defs.tags)
        .map_err(|e| e.join("; "))?;
    let host = Host {
        vm,
        hooks,
        player_ctor,
        monster_ctor,
        forget,
        after_blow,
        commands: commands::read_specs(&command_list),
        run_command,
        clauses,
        room_hooks,
        tags,
        stats: RefCell::new(ScriptStats::default()),
    };
    HOST.with(|h| *h.borrow_mut() = Some(Rc::new(host)));
    Ok(())
}

impl Host {
    /// A player handle (`sm.player(id)`) for a hook's arguments.
    pub fn player(&self, id: crate::SessionId) -> silvermere_script::mlua::Result<Value> {
        self.player_ctor.call(i64::from(id.0))
    }

    /// A monster handle (`sm.monster(n)`) for a hook's arguments.
    pub fn monster(
        &self,
        n: silvermere_types::ids::ActiveMonsterId,
    ) -> silvermere_script::mlua::Result<Value> {
        self.monster_ctor.call(i64::from(n.0))
    }

    /// A script global's value (sysop tools, tests).
    pub fn global<T: silvermere_script::mlua::FromLua>(
        &self,
        name: &str,
    ) -> silvermere_script::mlua::Result<T> {
        self.vm.lua().globals().get(name)
    }
}

/// Whether any script registered for `event`.
pub fn has_hooks(event: &str) -> bool {
    host().is_some_and(|h| {
        h.hooks
            .raw_get::<Option<Table>>(event)
            .ok()
            .flatten()
            .is_some_and(|t| t.raw_len() > 0)
    })
}

/// Calls every hook registered for `event`, in the order they registered, each under the
/// budget of `tier`, with the arguments `args` builds. Returns what each hook returned (a
/// hook that failed, ran out of budget or is switched off returns nothing). With no scripts,
/// or none for `event`, returns at once.
pub fn fire(
    world: &mut World,
    event: &str,
    tier: Tier,
    args: impl Fn(&Host, &Lua) -> silvermere_script::mlua::Result<MultiValue>,
) -> Vec<Value> {
    let Some(host) = host() else {
        return Vec::new();
    };
    let Ok(Some(list)) = host.hooks.raw_get::<Option<Table>>(event) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in list.sequence_values::<Table>().flatten() {
        let (Ok(f), Ok(file)) = (
            entry.raw_get::<Function>("fn"),
            entry.raw_get::<String>("file"),
        ) else {
            continue;
        };
        if let Some(v) = call_one(world, &file, event, tier, &f, &args) {
            out.push(v);
        }
    }
    out
}

/// Calls one script function `f` (from `file`, counted under `event`) at `tier` with the
/// arguments `args` builds; what it returned, or `None` when it failed, ran out of budget or
/// its script is switched off.
pub(crate) fn call_one(
    world: &mut World,
    file: &str,
    event: &str,
    tier: Tier,
    f: &Function,
    args: impl Fn(&Host, &Lua) -> silvermere_script::mlua::Result<MultiValue>,
) -> Option<Value> {
    let host = host()?;
    if host.stats.borrow().is_off(file) {
        return None;
    }
    let a = args(&host, host.vm.lua()).ok()?;
    // the call, and the kills it dealt, draw from RNG_guard's stream when it's on
    let result = with_script_rng(world, |world| {
        world.script_depth += 1;
        let mut api = api::EngineHost { world, tier };
        let result = host
            .vm
            .call_host::<Value>(f, a, host.vm.budget(tier), &mut api);
        let world = api.world;
        world.script_depth -= 1;
        // the kills the call dealt, after its own lines
        if world.script_depth == 0 {
            combat::finish_pending_kills(world);
        }
        result
    });
    let tripped = host.stats.borrow_mut().record(file, event, &result);
    if tripped {
        tracing::error!(
            target: "silvermere::script",
            file,
            "script switched off after running past its budget repeatedly; /scripts on {file} switches it back on"
        );
    }
    match result {
        Ok(o) => Some(o.value),
        Err(e) => {
            tracing::warn!(target: "silvermere::script", file, event, "script hook failed: {e}");
            None
        }
    }
}

/// `lua <name>` in a text script: runs the clause a script registered under `name` for the
/// player on `id`. `Some(false)` when it returned false (the line stops, as a failed check
/// does); `None` with no such clause or when it failed, which the line treats as done.
pub fn run_clause(world: &mut World, id: crate::SessionId, name: &str) -> Option<bool> {
    let h = host()?;
    let entry: Table = h.clauses.raw_get::<Option<Table>>(name).ok().flatten()?;
    let f: Function = entry.raw_get("fn").ok()?;
    let file: String = entry.raw_get("file").unwrap_or_default();
    let event = format!("clause:{name}");
    match call_one(world, &file, &event, Tier::Event, &f, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    }) {
        Some(Value::Boolean(false)) => Some(false),
        Some(_) => Some(true),
        None => None,
    }
}

/// A monster died (its carried items already dropped): `monster_loot(monster, killer)` hooks,
/// which may leave more in the room (`m:drop(item)`, `sm.loot.drop`). `killer` is nil when
/// nobody killed it.
pub fn on_monster_loot(
    world: &mut World,
    mon: silvermere_types::ids::ActiveMonsterId,
    killer: Option<crate::SessionId>,
    pet: Option<silvermere_types::ids::ActiveMonsterId>,
) {
    fire(world, "monster_loot", Tier::Event, |h, lua| {
        let k = match killer {
            Some(id) => h.player(id)?,
            None => Value::Nil,
        };
        let p = match pet {
            Some(n) => h.monster(n)?,
            None => Value::Nil,
        };
        (h.monster(mon)?, k, p).into_lua_multi(lua)
    });
}

/// An owned monster died: `pet_died(pet, killer)` hooks, the killer a monster (`by`), a
/// player, or nil.
pub fn on_pet_died(
    world: &mut World,
    pet: silvermere_types::ids::ActiveMonsterId,
    killer: Option<crate::SessionId>,
    by: Option<silvermere_types::ids::ActiveMonsterId>,
) {
    fire(world, "pet_died", Tier::Event, |h, lua| {
        let k = match (by, killer) {
            (Some(m), _) => h.monster(m)?,
            (None, Some(id)) => h.player(id)?,
            (None, None) => Value::Nil,
        };
        (h.monster(pet)?, k).into_lua_multi(lua)
    });
}

/// A monster attacks an owned monster: `pet_attacked(pet, attacker)` hooks, at the action
/// tier so they may set the pet on the attacker (`m:attack`).
pub fn on_pet_attacked(
    world: &mut World,
    pet: silvermere_types::ids::ActiveMonsterId,
    attacker: silvermere_types::ids::ActiveMonsterId,
) {
    fire(world, "pet_attacked", Tier::Action, |h, lua| {
        (h.monster(pet)?, h.monster(attacker)?).into_lua_multi(lua)
    });
}

/// A player who owns monsters starts attacking `target`, or attacks a new one:
/// `owner_attacks(owner, target)` hooks, at the action tier.
pub fn on_owner_attacks(
    world: &mut World,
    owner: crate::SessionId,
    target: silvermere_types::ids::ActiveMonsterId,
) {
    fire(world, "owner_attacks", Tier::Action, |h, lua| {
        (h.player(owner)?, h.monster(target)?).into_lua_multi(lua)
    });
}

/// A monster attacks a player who owns monsters: `owner_attacked(owner, attacker)` hooks,
/// each round it attacks, at the action tier.
pub fn on_owner_attacked(
    world: &mut World,
    owner: crate::SessionId,
    attacker: silvermere_types::ids::ActiveMonsterId,
) {
    fire(world, "owner_attacked", Tier::Action, |h, lua| {
        (h.player(owner)?, h.monster(attacker)?).into_lua_multi(lua)
    });
}

/// A player who owns monsters died: `owner_died(owner, pets)` hooks, `pets` a list of
/// monster handles.
pub fn on_owner_died(
    world: &mut World,
    owner: crate::SessionId,
    pets: &[silvermere_types::ids::ActiveMonsterId],
) {
    fire(world, "owner_died", Tier::Event, |h, lua| {
        let list = lua.create_table()?;
        for (i, &n) in pets.iter().enumerate() {
            list.raw_set(i + 1, h.monster(n)?)?;
        }
        (h.player(owner)?, list).into_lua_multi(lua)
    });
}

/// A player's level changed, by training or a sysop's tweak: `level_changed(player, old,
/// new)` hooks, where a pack can change what a player's pets get with the level.
pub fn on_level_changed(world: &mut World, id: crate::SessionId, old: u16, new: u16) {
    fire(world, "level_changed", Tier::Event, |h, lua| {
        (h.player(id)?, i64::from(old), i64::from(new)).into_lua_multi(lua)
    });
}

/// A resting player's rest tick came round (every 21st fast tick, when a resting player
/// heals): `rested(player)` hooks, where a pack can heal what rests with them. It fires
/// whether or not the player was hurt.
pub fn on_rested(world: &mut World, id: crate::SessionId) {
    fire(world, "rested", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
}

/// An owned monster couldn't follow its owner: `pet_left_behind(pet, owner)` hooks, the
/// owner nil when they aren't in the game. True when a hook returned true: keep it.
pub fn on_pet_left_behind(
    world: &mut World,
    pet: silvermere_types::ids::ActiveMonsterId,
    owner: Option<crate::SessionId>,
) -> bool {
    fire(world, "pet_left_behind", Tier::Event, |h, lua| {
        let o = match owner {
            Some(id) => h.player(id)?,
            None => Value::Nil,
        };
        (h.monster(pet)?, o).into_lua_multi(lua)
    })
    .into_iter()
    .any(|v| v == Value::Boolean(true))
}

/// The line a player is told when they can't do `action` to an owned monster: the first
/// string a `pet_refuses(player, pet, action)` hook returns, or `None` for the engine's.
pub fn pet_refusal(
    world: &mut World,
    id: crate::SessionId,
    pet: silvermere_types::ids::ActiveMonsterId,
    action: &str,
) -> Option<String> {
    fire(world, "pet_refuses", Tier::Action, |h, lua| {
        (h.player(id)?, h.monster(pet)?, action).into_lua_multi(lua)
    })
    .into_iter()
    .find_map(|v| match v {
        Value::String(s) => Some(s.to_string_lossy()),
        _ => None,
    })
}

/// A player entered the game: `login` hooks, with the player.
pub fn on_login(world: &mut World, id: crate::SessionId) {
    fire(world, "login", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
}

/// A player is leaving the game: `logout` hooks while the character is still there, then
/// the session's script state goes.
pub fn on_logout(world: &mut World, id: crate::SessionId) {
    fire(world, "logout", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
    forget_session(id);
}

/// May the player on `id` use `item` (`how`: "wear" or "wield")? `None` lets it be; a
/// `can_use` hook that returns `false` refuses with the stock line (`Some(None)`), one that
/// returns a string refuses with that line.
pub fn refuse_use(
    world: &mut World,
    id: crate::SessionId,
    item: silvermere_types::ids::ItemNo,
    how: &str,
) -> Option<Option<silvermere_text::Msg>> {
    let answers = fire(world, "can_use", Tier::Action, |h, lua| {
        (h.player(id)?, i64::from(item.0), how).into_lua_multi(lua)
    });
    for a in answers {
        match a {
            Value::Boolean(false) => return Some(None),
            Value::String(s) => {
                return Some(Some(silvermere_text::Msg::ScriptText {
                    text: s.to_string_lossy(),
                }));
            }
            _ => {}
        }
    }
    None
}

/// May monster `m` attack the player on `id`? `why` is "free" (its free swing at a player
/// walking out) or "watching" (HIDE, SNEAK, CLOSE and LOCK ask whether a monster here would
/// attack). A `monster_may_attack(monster, player, why)` hook that returns `false` says
/// no; anything else lets the game's own rules decide.
pub fn monster_may_attack(
    world: &mut World,
    m: silvermere_types::ids::ActiveMonsterId,
    id: crate::SessionId,
    why: &str,
) -> bool {
    if !has_hooks("monster_may_attack") {
        return true;
    }
    !fire(world, "monster_may_attack", Tier::Action, |h, lua| {
        (h.monster(m)?, h.player(id)?, why).into_lua_multi(lua)
    })
    .into_iter()
    .any(|v| matches!(v, Value::Boolean(false)))
}

/// May the player on `id` learn Kai power `spell`? Asked as TRAIN gives a Kai class the
/// powers of its level. A `learns_power(player, spell)` hook that returns `false` says no;
/// anything else lets the stock rule give it.
pub fn learns_power(
    world: &mut World,
    id: crate::SessionId,
    spell: silvermere_types::ids::SpellNo,
) -> bool {
    if !has_hooks("learns_power") {
        return true;
    }
    !fire(world, "learns_power", Tier::Action, |h, lua| {
        (h.player(id)?, i64::from(spell.0)).into_lua_multi(lua)
    })
    .into_iter()
    .any(|v| matches!(v, Value::Boolean(false)))
}

/// Whether a typed CAST or INVOKE of `spell` leaves the player's auto-combat on: true when
/// any `keeps_combat(player, spell)` hook answers `true`. Without one every cast stops it.
pub fn keeps_combat(
    world: &mut World,
    id: crate::SessionId,
    spell: silvermere_types::ids::SpellNo,
) -> bool {
    if !has_hooks("keeps_combat") {
        return false;
    }
    fire(world, "keeps_combat", Tier::Action, |h, lua| {
        (h.player(id)?, i64::from(spell.0)).into_lua_multi(lua)
    })
    .into_iter()
    .any(|v| matches!(v, Value::Boolean(true)))
}

/// Where the player on `id` comes in the next combat round: the highest number any
/// `round_order(player)` hook answers. Above 0 puts them first, before the monsters and
/// the other players; 0 (no hook, or no number) leaves the stock order.
pub fn round_order(world: &mut World, id: crate::SessionId) -> i64 {
    fire(world, "round_order", Tier::Action, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    })
    .into_iter()
    .filter_map(|v| match v {
        Value::Integer(n) => Some(n),
        Value::Number(n) => Some(n as i64),
        _ => None,
    })
    .max()
    .unwrap_or(0)
}

/// The player's worn or wielded items changed: `equip_changed` hooks, with the player.
pub fn on_equip_changed(world: &mut World, id: crate::SessionId) {
    fire(world, "equip_changed", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
}

/// A combat round ended: `round_tick` hooks, with no arguments (scripts walk
/// `sm.players()` for what they track).
pub fn on_round(world: &mut World) {
    fire(world, "round_tick", Tier::Event, |_, lua| {
        ().into_lua_multi(lua)
    });
    rooms::tick(world);
    rooms::run_queued(world);
}

/// Runs the functions a blow's hooks handed to `sm.after_blow`, now the blow or round is
/// over, under one Action-tier budget. Called after each attack and each extra blow, and
/// from the fast cycle for any a hook outside an attack handed over.
pub fn run_after_blow(world: &mut World) {
    if world.script_after_blow == 0 {
        return;
    }
    world.script_after_blow = 0;
    let Some(host) = host() else {
        return;
    };
    let f = host.after_blow.clone();
    call_one(
        world,
        "after a blow",
        "after_blow",
        Tier::Action,
        &f,
        |_, lua| ().into_lua_multi(lua),
    );
}

/// Drops a session's script state (`sm.session`) when it leaves the game.
pub fn forget_session(id: crate::SessionId) {
    if let Some(h) = host() {
        let _ = h.forget.call::<()>(i64::from(id.0));
    }
}

/// Where `sm.debug_write` appends its lines (`[scripts.debug]`, design/debug-plan.md E3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugSink {
    /// The folder the files go in, made when the first line is written.
    pub dir: std::path::PathBuf,
    /// The most one file may hold, in bytes; past it the file becomes `<name>.log.1`
    /// (replacing the last one) and a new one starts.
    pub max_bytes: u64,
}

impl DebugSink {
    /// Appends `line` to `<scope>--<name>.log`, rolling the file over first when the line
    /// would take it past the cap.
    pub fn append(&self, scope: &str, name: &str, line: &str) -> std::io::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(format!("{scope}--{name}.log"));
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if len > 0 && len + line.len() as u64 + 1 > self.max_bytes {
            let mut old = path.clone().into_os_string();
            old.push(".1");
            std::fs::rename(&path, old)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(f, "{line}")
    }
}

/// Whether `name` is a good debug file name: 1-48 lower-case letters, digits, `_` and `-`,
/// starting with a letter or digit.
pub fn valid_debug_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.len() <= 48
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}
