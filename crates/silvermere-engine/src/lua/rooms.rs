//! Room hooks (design/rooms.md, Part 2): Lua functions run before and after something enters
//! or leaves a room, and on a room tick.
//!
//! Scripts register them with `sm.room.on(event, filter, fn)`, or `on = { ... }` in a room's
//! definition. The prelude files each one under its event and every map its filter names;
//! the engine looks a room's map up there and checks the rest of the filter (rooms, room
//! type, who) itself, so no Lua runs for a room nobody hooked.
//!
//! - `before_enter` runs before a player walks in, and may refuse: a hook returning `false`,
//!   or a line to tell the player, keeps them out. Any other arrival (a teleport, a summons,
//!   a map change, a respawn) runs it too, with `ctx.forced`, and can't be refused.
//! - `before_exit` runs before a player walks out, and may refuse the same way. Other ways
//!   out can't be refused.
//! - `after_exit` and `after_enter` run once the event's move is over, after the rooms and
//!   lines the move shows, every way in and out.
//! - `tick` runs each combat round for each hooked room with a player or a monster in it.
//! - `before_spawn` runs before a monster is made in a room, once the spawn's own rules let
//!   it. It sees why (`ctx.reason`) and the kind (`ctx.monster`), and may set the arrival line
//!   (`ctx.arrive`). A `who` filter takes it as a monster's.
//!
//! A hook that moves someone sets off the hooks of the rooms involved in turn. Past
//! [`MAX_DEPTH`] the move goes ahead without hooks and the server logs it, so two rooms
//! that bounce a player between them can't hang the game.

use silvermere_script::Tier;
use silvermere_script::mlua::{Function, IntoLuaMulti, Lua, Table, Value};
use silvermere_text::Msg;
use silvermere_types::enums::Direction;
use silvermere_types::ids::{ActiveMonsterId, MonsterNo, RoomKey};

use super::{Host, call_one, host};
use crate::tell::tell_user;
use crate::{SessionId, World};

/// Hooks within hooks, past which a move runs none.
pub const MAX_DEPTH: u32 = 8;

/// Who or what set a room hook off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Player(SessionId),
    Monster(ActiveMonsterId),
}

impl Who {
    fn kind(self) -> &'static str {
        match self {
            Who::Player(_) => "player",
            Who::Monster(_) => "monster",
        }
    }

    fn id(self) -> i64 {
        match self {
            Who::Player(s) => i64::from(s.0),
            Who::Monster(m) => i64::from(m.0),
        }
    }
}

/// An after-hook waiting for the end of the event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomEvent {
    pub event: &'static str,
    pub room: RoomKey,
    pub who: Who,
    /// After an exit: where it went; after an entry: where it came from.
    pub other: Option<RoomKey>,
    pub how: &'static str,
    pub forced: bool,
}

/// The room hooks' part of the world.
#[derive(Debug, Clone, Default)]
pub struct RoomHookState {
    /// The walk a `before_enter` hook let through: the move that follows doesn't ask again.
    pub asked: Option<(SessionId, RoomKey)>,
    /// The after-hooks of the moves made so far this event.
    pub queued: Vec<RoomEvent>,
    /// Hooks running now, one inside another.
    pub depth: u32,
    /// `before_` hooks running now: a move made inside one would race the move it asks
    /// about, so `sm.room.move` refuses there.
    pub before: u32,
}

/// One hook call's details, as the script's `ctx` gets them.
struct Ctx<'a> {
    event: &'static str,
    room: RoomKey,
    who: Option<Who>,
    from: Option<RoomKey>,
    to: Option<RoomKey>,
    how: &'a str,
    dir: Option<Direction>,
    forced: bool,
}

/// Whether any hook for `event` names map `map`.
fn hooked(host: &Host, event: &str, map: u32) -> bool {
    host.room_hooks
        .raw_get::<Option<Table>>(event)
        .ok()
        .flatten()
        .and_then(|by_map| {
            by_map
                .raw_get::<Option<Table>>(i64::from(map))
                .ok()
                .flatten()
        })
        .is_some_and(|list| list.raw_len() > 0)
}

/// What a room has in it, for a tick's `who` filter.
#[derive(Debug, Clone, Copy, Default)]
struct Occupants {
    players: bool,
    monsters: bool,
}

/// The hooks for `event` whose filters take the room `key` and `who` (a tick: what's in the
/// room), in the order they registered.
fn matching(
    host: &Host,
    world: &World,
    event: &str,
    key: RoomKey,
    who: Option<Who>,
    occupants: Occupants,
) -> Vec<(Function, String)> {
    let Some(list) = host
        .room_hooks
        .raw_get::<Option<Table>>(event)
        .ok()
        .flatten()
        .and_then(|by_map| {
            by_map
                .raw_get::<Option<Table>>(i64::from(key.map.0))
                .ok()
                .flatten()
        })
    else {
        return Vec::new();
    };
    let room_type = world.room(key).map(|r| format!("{:?}", r.room_type));
    let mut out = Vec::new();
    for entry in list.sequence_values::<Table>().flatten() {
        if let Ok(Some(rooms)) = entry.raw_get::<Option<Table>>("rooms")
            && rooms
                .raw_get::<Option<bool>>(i64::from(key.room.0))
                .ok()
                .flatten()
                != Some(true)
        {
            continue;
        }
        if let Ok(Some(t)) = entry.raw_get::<Option<String>>("room_type")
            && !room_type
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(&t))
        {
            continue;
        }
        if let Ok(Some(w)) = entry.raw_get::<Option<String>>("who") {
            let takes = match who {
                Some(who) => who.kind() == w,
                None => match w.as_str() {
                    "player" => occupants.players,
                    _ => occupants.monsters,
                },
            };
            if !takes {
                continue;
            }
        }
        if let (Ok(f), Ok(file)) = (
            entry.raw_get::<Function>("fn"),
            entry.raw_get::<String>("file"),
        ) {
            out.push((f, file));
        }
    }
    out
}

fn key_table(lua: &Lua, k: RoomKey) -> silvermere_script::mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("map", i64::from(k.map.0))?;
    t.set("room", i64::from(k.room.0))?;
    Ok(t)
}

fn ctx_table(lua: &Lua, c: &Ctx<'_>) -> silvermere_script::mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("event", c.event)?;
    t.set("room", key_table(lua, c.room)?)?;
    if let Some(who) = c.who {
        let w = lua.create_table()?;
        w.set("kind", who.kind())?;
        w.set("id", who.id())?;
        t.set("who", w)?;
    }
    if let Some(k) = c.from {
        t.set("from", key_table(lua, k)?)?;
    }
    if let Some(k) = c.to {
        t.set("to", key_table(lua, k)?)?;
    }
    if !c.how.is_empty() {
        t.set("how", c.how)?;
    }
    if let Some(d) = c.dir {
        t.set("dir", format!("{d:?}").to_ascii_lowercase())?;
    }
    t.set("forced", c.forced)?;
    Ok(t)
}

fn handle(h: &Host, who: Option<Who>) -> silvermere_script::mlua::Result<Value> {
    match who {
        Some(Who::Player(id)) => h.player(id),
        Some(Who::Monster(m)) => h.monster(m),
        None => Ok(Value::Nil),
    }
}

/// Runs the hooks `c` sets off; each hook's answer. Nothing past [`MAX_DEPTH`].
fn run(world: &mut World, c: &Ctx<'_>, occupants: Occupants) -> Vec<Value> {
    let Some(h) = host() else {
        return Vec::new();
    };
    if !hooked(&h, c.event, c.room.map.0) {
        return Vec::new();
    }
    if world.room_hooks.depth >= MAX_DEPTH {
        tracing::warn!(
            target: "silvermere::script",
            event = c.event,
            map = c.room.map.0,
            room = c.room.room.0,
            "room hooks nested {MAX_DEPTH} deep: this one is skipped"
        );
        return Vec::new();
    }
    let hooks = matching(&h, world, c.event, c.room, c.who, occupants);
    if hooks.is_empty() {
        return Vec::new();
    }
    let event = format!("room:{}", c.event);
    let tier = if c.event == "tick" {
        Tier::Event
    } else {
        Tier::Action
    };
    let before = c.event.starts_with("before_");
    world.room_hooks.depth += 1;
    world.room_hooks.before += u32::from(before);
    let mut out = Vec::new();
    for (f, file) in hooks {
        if let Some(v) = call_one(world, &file, &event, tier, &f, |h, lua| {
            (ctx_table(lua, c)?, handle(h, c.who)?).into_lua_multi(lua)
        }) {
            out.push(v);
        }
    }
    world.room_hooks.depth -= 1;
    world.room_hooks.before -= u32::from(before);
    out
}

/// Whether any `before_spawn` hook names `room`'s map: the cheap test before
/// [`before_spawn`], so a spawn with no hooks costs a lookup.
pub fn spawn_hooked(room: RoomKey) -> bool {
    host().is_some_and(|h| hooked(&h, "before_spawn", room.map.0))
}

/// The `before_spawn` hooks for a monster of kind `kind` about to be made in `room` (`reason`:
/// `pass`, `lair`, `specmon`, `preload`, `script`, `summon`, `sysop` or `action`). Each hook
/// gets the same `ctx`, so a later one sees what an earlier one set. Returns the arrival line
/// they left in `ctx.arrive`, if it's a string; anything else there is ignored and logged.
pub fn before_spawn(
    world: &mut World,
    room: RoomKey,
    reason: &'static str,
    kind: MonsterNo,
) -> Option<String> {
    let h = host()?;
    if world.room_hooks.depth >= MAX_DEPTH {
        tracing::warn!(
            target: "silvermere::script",
            event = "before_spawn",
            map = room.map.0,
            room = room.room.0,
            "room hooks nested {MAX_DEPTH} deep: this one is skipped"
        );
        return None;
    }
    // the monster isn't made yet: a `who = 'monster'` filter takes it, `who = 'player'` doesn't
    let occupants = Occupants {
        players: false,
        monsters: true,
    };
    let hooks = matching(&h, world, "before_spawn", room, None, occupants);
    if hooks.is_empty() {
        return None;
    }
    let c = Ctx {
        event: "before_spawn",
        room,
        who: None,
        from: None,
        to: None,
        how: "",
        dir: None,
        forced: false,
    };
    let ctx = ctx_table(h.vm.lua(), &c).ok()?;
    ctx.raw_set("reason", reason).ok()?;
    ctx.raw_set("monster", i64::from(kind.0)).ok()?;
    world.room_hooks.depth += 1;
    world.room_hooks.before += 1;
    for (f, file) in hooks {
        call_one(
            world,
            &file,
            "room:before_spawn",
            Tier::Action,
            &f,
            |_, lua| (ctx.clone(), Value::Nil).into_lua_multi(lua),
        );
    }
    world.room_hooks.depth -= 1;
    world.room_hooks.before -= 1;
    match ctx.raw_get::<Value>("arrive") {
        Ok(Value::String(line)) => Some(line.to_string_lossy()),
        Ok(Value::Nil) => None,
        Ok(other) => {
            tracing::warn!(
                target: "silvermere::script",
                map = room.map.0,
                room = room.room.0,
                "before_spawn: ctx.arrive is a {}, not a line: ignored",
                other.type_name()
            );
            None
        }
        Err(_) => None,
    }
}

/// Whether the answers let the move through; a refusal's lines are told to `id`.
fn allowed(world: &mut World, id: SessionId, answers: Vec<Value>) -> bool {
    let mut ok = true;
    for v in answers {
        match v {
            Value::Boolean(false) => ok = false,
            Value::String(s) => {
                ok = false;
                let text = s.to_string_lossy();
                tell_user(world, id, Msg::ScriptText { text });
            }
            _ => {}
        }
    }
    ok
}

fn player_room(world: &World, id: SessionId) -> Option<RoomKey> {
    world.session(id).and_then(|s| s.room_key())
}

/// A player about to walk into `to`: the `before_enter` hooks, which may refuse. A walk
/// let through isn't asked again when the move happens.
pub fn before_walk_in(world: &mut World, id: SessionId, to: RoomKey) -> bool {
    let from = player_room(world, id);
    let c = Ctx {
        event: "before_enter",
        room: to,
        who: Some(Who::Player(id)),
        from,
        to: None,
        how: "walk",
        dir: None,
        forced: false,
    };
    let answers = run(world, &c, Occupants::default());
    if !allowed(world, id, answers) {
        return false;
    }
    world.room_hooks.asked = Some((id, to));
    true
}

/// A player about to walk out of `from` through `dir`, towards `to`: the `before_exit`
/// hooks, which may refuse.
pub fn before_walk_out(
    world: &mut World,
    id: SessionId,
    from: RoomKey,
    to: RoomKey,
    dir: Direction,
) -> bool {
    let c = Ctx {
        event: "before_exit",
        room: from,
        who: Some(Who::Player(id)),
        from: None,
        to: Some(to),
        how: "walk",
        dir: Some(dir),
        forced: false,
    };
    let answers = run(world, &c, Occupants::default());
    allowed(world, id, answers)
}

/// A player about to be put into `to` from `from` (`set_user_location`): a walk asked
/// already is a walk; anything else is a teleport, which runs `before_enter` forced. How
/// the player came, for the after-hooks.
pub fn entering(world: &mut World, id: SessionId, to: RoomKey, from: RoomKey) -> &'static str {
    if world.room_hooks.asked.take() == Some((id, to)) {
        return "walk";
    }
    let c = Ctx {
        event: "before_enter",
        room: to,
        who: Some(Who::Player(id)),
        from: Some(from),
        to: None,
        how: "teleport",
        dir: None,
        forced: true,
    };
    run(world, &c, Occupants::default());
    "teleport"
}

/// A player put somewhere a hook can't refuse, a death's respawn: `before_enter` forced.
pub fn forced_entry(
    world: &mut World,
    id: SessionId,
    to: RoomKey,
    from: RoomKey,
    how: &'static str,
) {
    let c = Ctx {
        event: "before_enter",
        room: to,
        who: Some(Who::Player(id)),
        from: Some(from),
        to: None,
        how,
        dir: None,
        forced: true,
    };
    run(world, &c, Occupants::default());
}

/// `who` has moved from `from` to `to`: the after-hooks wait for the end of the event.
pub fn moved(
    world: &mut World,
    who: Who,
    from: RoomKey,
    to: RoomKey,
    exit_how: &'static str,
    enter_how: &'static str,
    forced: bool,
) {
    let Some(h) = host() else {
        return;
    };
    if from != to && hooked(&h, "after_exit", from.map.0) {
        world.room_hooks.queued.push(RoomEvent {
            event: "after_exit",
            room: from,
            who,
            other: Some(to),
            how: exit_how,
            forced: false,
        });
    }
    if hooked(&h, "after_enter", to.map.0) {
        world.room_hooks.queued.push(RoomEvent {
            event: "after_enter",
            room: to,
            who,
            other: Some(from),
            how: enter_how,
            forced,
        });
    }
}

/// Runs the after-hooks the event's moves queued, and those their hooks' moves queue, up to
/// [`MAX_DEPTH`] rounds of them.
pub fn run_queued(world: &mut World) {
    for _ in 0..MAX_DEPTH {
        let queued = std::mem::take(&mut world.room_hooks.queued);
        if queued.is_empty() {
            return;
        }
        for e in queued {
            let (from, to) = match e.event {
                "after_exit" => (None, e.other),
                _ => (e.other, None),
            };
            let c = Ctx {
                event: e.event,
                room: e.room,
                who: Some(e.who),
                from,
                to,
                how: e.how,
                dir: None,
                forced: e.forced,
            };
            run(world, &c, Occupants::default());
        }
    }
    let left = std::mem::take(&mut world.room_hooks.queued);
    if !left.is_empty() {
        tracing::warn!(
            target: "silvermere::script",
            count = left.len(),
            "room after-hooks kept moving players {MAX_DEPTH} rounds over: the rest are skipped"
        );
    }
}

/// The combat round's room tick: each hooked room with a player or a monster in it, once.
pub fn tick(world: &mut World) {
    let Some(h) = host() else {
        return;
    };
    let Ok(Some(by_map)) = h.room_hooks.raw_get::<Option<Table>>("tick") else {
        return;
    };
    if by_map.pairs::<Value, Value>().next().is_none() {
        return;
    }
    let mut rooms: std::collections::BTreeMap<RoomKey, Occupants> = Default::default();
    for id in world.session_ids() {
        if !world.is_in_game(id) {
            continue;
        }
        if let Some(k) = player_room(world, id)
            && hooked(&h, "tick", k.map.0)
        {
            rooms.entry(k).or_default().players = true;
        }
    }
    for (k, st) in &world.room_state {
        if st.monsters.iter().any(|m| m.0 != 0) && hooked(&h, "tick", k.map.0) {
            rooms.entry(*k).or_default().monsters = true;
        }
    }
    for (room, occupants) in rooms {
        let c = Ctx {
            event: "tick",
            room,
            who: None,
            from: None,
            to: None,
            how: "",
            dir: None,
            forced: false,
        };
        run(world, &c, occupants);
    }
}
