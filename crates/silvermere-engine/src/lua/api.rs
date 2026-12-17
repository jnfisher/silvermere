//! The world API scripts call: the Lua prelude that defines `sm.*`, and the operations it
//! reaches through the VM's op entry, carried out here against `World`.

use silvermere_rules::rng::Rng;
use silvermere_script::mlua::{FromLua, IntoLua, IntoLuaMulti, Lua, MultiValue, Value};
use silvermere_script::{Host, Tier};
use silvermere_text::Msg;

use crate::tell::{Noise, TellBlind, tell_room, tell_user};
use crate::{SessionId, World};

/// Defines `sm.on`, player handles, `sm.players`, `sm.session` and the tell functions over
/// the op entry it's called with; returns the pieces the engine keeps.
pub(super) const PRELUDE: &str = r#"
local op = ...
local rawget, setmetatable, tostring, type, error = rawget, setmetatable, tostring, type, error

local hooks = {}
function sm.on(event, fn)
  if type(event) ~= 'string' or type(fn) ~= 'function' then
    error('sm.on(event, function)', 2)
  end
  local list = hooks[event]
  if not list then list = {} hooks[event] = list end
  list[#list + 1] = { fn = fn, file = sm.__file or '?' }
end

-- pack events (design/module-hooks.md): a pack declares an event at load and gets back the
-- function that fires it; other packs subscribe with sm.on('pack:name', fn)
local events, emitting = {}, 0
local MAX_EMIT_DEPTH = 8
local RETURNS = { none = true, first = true, edit = true }
function sm.event(spec)
  if sm.__file == nil then error('sm.event: declare events while the script loads', 2) end
  if type(spec) ~= 'table' or type(spec.name) ~= 'string' then
    error('sm.event{ name = ..., returns = ... }', 2)
  end
  local name = spec.name
  if not name:match('^[a-z][a-z0-9_]*$') or #name > 48 then
    error('sm.event: `' .. name .. '`: a name is lower-case letters, digits and _', 2)
  end
  local returns = spec.returns or 'none'
  if not RETURNS[returns] then
    error('sm.event: returns is none, first or edit, not `' .. tostring(returns) .. '`', 2)
  end
  local pack = sm.__file:match('^packs/([^/]+)/.') or 'scripts'
  local full = pack .. ':' .. name
  if events[full] then error('sm.event: `' .. full .. '` is declared twice', 2) end
  events[full] = { pack = pack, name = name, returns = returns, file = sm.__file }
  return function(...)
    local list = hooks[full]
    if not list or #list == 0 then return nil end
    if emitting >= MAX_EMIT_DEPTH then
      op('script_warn', sm.__file or '?', full .. ': events nested too deep; not fired')
      return nil
    end
    emitting = emitting + 1
    local answer
    for i = 1, #list do
      local entry = list[i]
      local ok, r = pcall(entry.fn, ...)
      if not ok then
        op('script_warn', entry.file, full .. ': ' .. tostring(r))
      elseif returns == 'first' and r ~= nil then
        answer = r
        break
      end
    end
    emitting = emitting - 1
    return answer
  end
end

-- the server's clock: Unix seconds, UTC
function sm.now() return op('now') end

-- a line for the server-side debug file `<pack>--<name>.log` ([scripts.debug]); false
-- when the sysop has it off
function sm.debug_write(name, line)
  return op('debug_write', name, tostring(line))
end

-- the declared pack events, sorted by name: every pack's, or only `pack`'s
function sm.events(pack)
  if pack ~= nil and type(pack) ~= 'string' then error('sm.events(pack or nil)', 2) end
  local out = {}
  for full, e in pairs(events) do
    if pack == nil or e.pack == pack then
      out[#out + 1] = { name = full, pack = e.pack, event = e.name, returns = e.returns }
    end
  end
  table.sort(out, function(a, b) return a.name < b.name end)
  return out
end

-- whether anything subscribes to `event` (a pack event or an engine one): cheap, for
-- skipping work nobody will see
function sm.listening(event)
  local list = hooks[event]
  return list ~= nil and #list > 0
end

local Player = {}
local player_mt = {
  __index = function(t, k)
    local m = Player[k]
    if m ~= nil then return m end
    return op('player_get', rawget(t, 'id'), k)
  end,
  __newindex = function() error('player fields are read-only; use the methods', 2) end,
  __eq = function(a, b) return rawget(a, 'id') == rawget(b, 'id') end,
  __tostring = function(t) return 'player ' .. tostring(rawget(t, 'id')) end,
}
local function player(id) return setmetatable({ id = id }, player_mt) end
sm.player = player

-- p:tell(text, colour) or p:tell(text, { tag = 'dbg', colour = 'cyan' }): a tagged line
-- starts `[tag] ` exactly, for a client to match (design/debug-plan.md, E4)
function Player.tell(p, text, colour)
  text = tostring(text)
  if type(colour) == 'table' then
    local tag = colour.tag
    if tag ~= nil then
      if type(tag) ~= 'string' or not tag:match('^[a-z][a-z0-9_]*$') or #tag > 16 then
        error('tell: a tag is 1-16 lower-case letters, digits and _', 2)
      end
      text = '[' .. tag .. '] ' .. text
    end
    colour = colour.colour
  end
  op('tell', rawget(p, 'id'), text, colour)
end
function Player.wearing(p, location) return op('wearing', rawget(p, 'id'), location) end
function Player.carries(p) return op('carried', rawget(p, 'id')) end

local Monster = {}
local monster_mt = {
  __index = function(t, k)
    local m = Monster[k]
    if m ~= nil then return m end
    return op('monster_get', rawget(t, 'id'), k)
  end,
  __newindex = function() error('monster fields are read-only; use the methods', 2) end,
  __eq = function(a, b) return rawget(a, 'id') == rawget(b, 'id') end,
  __tostring = function(t) return 'monster ' .. tostring(rawget(t, 'id')) end,
}
local function monster(id) return setmetatable({ id = id }, monster_mt) end
sm.monster = monster

function Monster.knock_down(m, rounds) op('knock_down', rawget(m, 'id'), rounds or 1) end
function Monster.stun(m, rounds) op('stun', rawget(m, 'id'), rounds or 1) end
function Monster.damage(m, spec)
  if type(spec) == 'number' then spec = { amount = spec } end
  local by = spec.by
  if type(by) == 'table' then by = rawget(by, 'id') end
  return op('damage', rawget(m, 'id'), spec.amount or 0, spec.element, by, spec.armour and true or false)
end

function Player.has_spell(p, n)
  if math.type(n) ~= 'integer' then error('p:has_spell(spell number)', 2) end
  return op('spell_rounds', rawget(p, 'id'), n)
end
-- the spellbook as SPELLS and POWERS list it: { spell, level, cost, short, name } each,
-- and whether the class is Kai
function Player.book(p)
  local rows, kai = op('book', rawget(p, 'id'))
  return rows, kai
end
function Player.heal(p, amount)
  if math.type(amount) ~= 'integer' or amount < 0 then error('p:heal(whole number, 0 or more)', 2) end
  return op('player_heal', rawget(p, 'id'), amount)
end
-- the tier the script runs at: 'blow', 'action', 'event' or 'load'
function sm.tier() return op('script_tier') end
-- functions a blow's hooks hand over, run at the Action tier once the blow is over
-- (sm.__after_blow)
local after_blow = {}
function sm.after_blow(fn)
  if type(fn) ~= 'function' then error('sm.after_blow(function)', 2) end
  if op('script_tier') ~= 'blow' then
    error("sm.after_blow: only in a blow's hooks (sm.tier() == 'blow'); elsewhere, do it now", 2)
  end
  after_blow[#after_blow + 1] = fn
  op('after_blow')
end
local function run_after_blow()
  local q = after_blow
  after_blow = {}
  local first
  for _, fn in ipairs(q) do
    local fine, err = pcall(fn)
    if not fine and first == nil then first = err end
  end
  if first ~= nil then error(first, 0) end
end
local function not_in_a_blow(what)
  if op('script_tier') == 'blow' then
    error(what .. ": not in a blow's hooks: hand it to sm.after_blow (commons.walk does)", 3)
  end
end
-- a walk through an exit, as a typed move but made at once: ok and the way, or false and why
function Player.walk(p, dir)
  if type(dir) ~= 'string' then error('p:walk(direction)', 2) end
  not_in_a_blow('p:walk')
  return op('player_walk', rawget(p, 'id'), dir)
end
function Player.add_mana(p, amount)
  if math.type(amount) ~= 'integer' or amount < 0 then error('p:add_mana(whole number, 0 or more)', 2) end
  return op('add_mana', rawget(p, 'id'), amount)
end
-- takes mana (Kai) as a power's cost would: true if the player had that much, else false and
-- nothing is taken
function Player.spend_mana(p, amount)
  if math.type(amount) ~= 'integer' or amount < 0 then error('p:spend_mana(whole number, 0 or more)', 2) end
  return op('spend_mana', rawget(p, 'id'), amount)
end

function Monster.add_spell(m, spell, rounds, value)
  if math.type(spell) ~= 'integer' or math.type(rounds) ~= 'integer' or rounds < 1
    or (value ~= nil and math.type(value) ~= 'integer') then
    error('m:add_spell(spell number, rounds 1 or more, value or nil)', 2)
  end
  return op('monster_add_spell', rawget(m, 'id'), spell, rounds, value)
end
function Monster.resist(m, element) return op('monster_resist', rawget(m, 'id'), element) end

-- a walk through an exit, or the first of a list that works: ok and the way it went, or
-- false and why not (the last exit's refusal)
local walk_usage = "m:walk(direction or { direction, ... }, { forced = true, quiet = true, followers = false } or nil)"
function Monster.walk(m, dir, opts)
  local dirs = dir
  if type(dir) == 'string' then dirs = { dir } end
  if type(dirs) ~= 'table' then error(walk_usage, 2) end
  local list = {}
  for i, d in ipairs(dirs) do
    if type(d) ~= 'string' then error(walk_usage, 2) end
    list[i] = d
  end
  if opts ~= nil and type(opts) ~= 'table' then error(walk_usage, 2) end
  opts = opts or {}
  local followers = opts.followers
  if followers ~= nil and type(followers) ~= 'boolean' then error(walk_usage, 2) end
  not_in_a_blow('m:walk')
  return op('monster_walk', rawget(m, 'id'), table.concat(list, ' '),
    opts.forced and true or false, opts.quiet and true or false, followers)
end
function Monster.heal(m, amount)
  if math.type(amount) ~= 'integer' or amount < 0 then error('m:heal(whole number, 0 or more)', 2) end
  return op('monster_heal', rawget(m, 'id'), amount)
end

local function blow_opts(spec)
  spec = spec or {}
  local t = spec.target
  if type(t) == 'table' then t = rawget(t, 'id') end
  if spec.hit_chance ~= nil then
    error('hit_chance: a sure blow is commons.combat.extra_blow (the commons pack)', 3)
  end
  local v = spec.dealt_pct
  if v ~= nil and (math.type(v) ~= 'integer' or v < 0 or v > 100) then
    error('dealt_pct: a whole number from 0 to 100', 3)
  end
  return t, spec.weapon, spec.hit_pct or 0, spec.damage_pct or 0, spec.crit_add or 0,
    spec.dealt_pct or 0
end
function Player.extra_blow(p, spec)
  local outcome, damage, killed, critical = op('extra_blow', rawget(p, 'id'), blow_opts(spec))
  return { outcome = outcome, damage = damage, killed = killed, critical = critical }
end
function Player.counter(p, spec) op('queue_counter', rawget(p, 'id'), blow_opts(spec)) end

local Spell = {}
local spell_mt = {
  __index = function(t, k)
    local m = Spell[k]
    if m ~= nil then return m end
    return op('spell_get', rawget(t, 'number'), k)
  end,
  __newindex = function() error('spell fields are read-only', 2) end,
}
function sm.spell(n)
  if type(n) ~= 'number' then error('sm.spell(number)', 2) end
  return setmetatable({ number = n }, spell_mt)
end

function Player.monsters_here(p)
  local out = {}
  for i, n in ipairs(op('room_monsters', rawget(p, 'id'))) do out[i] = monster(n) end
  return out
end

-- standing changes a script makes to a character (Duck and Cover's resistance)
function Player.set_mod(p, name, value) op('set_mod', rawget(p, 'id'), name, value) end
function Player.mod(p, name) return op('get_mod', rawget(p, 'id'), name) end

local Item = {}
local item_mt = {
  __index = function(t, k)
    local m = Item[k]
    if m ~= nil then return m end
    return op('item_get', rawget(t, 'number'), k)
  end,
  __newindex = function() error('item fields are read-only', 2) end,
  __eq = function(a, b) return rawget(a, 'number') == rawget(b, 'number') end,
  __tostring = function(t) return 'item ' .. tostring(rawget(t, 'number')) end,
}
function sm.item(n)
  if type(n) ~= 'number' then error('sm.item(number)', 2) end
  return setmetatable({ number = n }, item_mt)
end
function Item.has_tag(it, tag) return op('item_has_tag', rawget(it, 'number'), tag) end
function Player.say_room(p, text, colour)
  op('say_room', rawget(p, 'id'), tostring(text), colour)
end

function sm.players()
  local out = {}
  for i, id in ipairs(op('players')) do out[i] = player(id) end
  return out
end

local commands = {}
function sm.command(spec)
  if type(spec) ~= 'table' or type(spec.word) ~= 'string' or type(spec.run) ~= 'function' then
    error('sm.command{ word = "name", run = function(player, words, rest) ... end }', 2)
  end
  if spec.allow ~= nil and type(spec.allow) ~= 'function' then
    error('sm.command: allow is a function(player) returning true or false', 2)
  end
  local word = spec.word:lower()
  if not word:match('^[%a/#][%w_]*$') then
    error('sm.command: a word is letters and digits, after a letter, / or #', 2)
  end
  local min = spec.min or #word
  if type(min) ~= 'number' or min < 1 or min > #word then
    error('sm.command: min is 1 to the length of the word', 2)
  end
  commands[#commands + 1] = { word = word, min = min, run = spec.run, allow = spec.allow,
                              file = sm.__file or '?' }
end
local function run_command(i, p, words, rest)
  local c = commands[i]
  if c == nil then return false end
  if c.allow ~= nil and not c.allow(p) then return false end
  return c.run(p, words, rest) ~= false
end

-- saved values, kept with the character across logoffs: strings, numbers, booleans and
-- tables of them (design/script-store.md). Reading gives a copy; assigning saves.
local SAVED_ID, SAVED_PACK = {}, {}
local saved_methods = {}
function saved_methods.update(t, k, fn)
  local v = fn(t[k])
  t[k] = v
  return v
end
function saved_methods.keys(t)
  return op('saved_keys', rawget(t, SAVED_ID), rawget(t, SAVED_PACK))
end
local saved_mt = {
  __index = function(t, k)
    local m = saved_methods[k]
    if m ~= nil then return m end
    return op('saved_get', rawget(t, SAVED_ID), tostring(k), nil, rawget(t, SAVED_PACK))
  end,
  __newindex = function(t, k, v)
    if saved_methods[k] ~= nil then
      error("sm.saved: '" .. k .. "' is a method, so it can't be a key", 2)
    end
    op('saved_set', rawget(t, SAVED_ID), tostring(k), v, rawget(t, SAVED_PACK))
  end,
}
function sm.saved(p, pack)
  local id = type(p) == 'table' and rawget(p, 'id') or p
  return setmetatable({ [SAVED_ID] = id, [SAVED_PACK] = pack }, saved_mt)
end

-- values for the whole world: the same, with no character
local world_methods = {}
function world_methods.update(t, k, fn)
  local v = fn(t[k])
  t[k] = v
  return v
end
function world_methods.keys(t)
  return op('saved_world_keys', rawget(t, SAVED_PACK))
end
local world_mt = {
  __index = function(t, k)
    local m = world_methods[k]
    if m ~= nil then return m end
    return op('saved_world_get', tostring(k), nil, rawget(t, SAVED_PACK))
  end,
  __newindex = function(t, k, v)
    if world_methods[k] ~= nil then
      error("sm.saved_world: '" .. k .. "' is a method, so it can't be a key", 2)
    end
    op('saved_world_set', tostring(k), v, rawget(t, SAVED_PACK))
  end,
}
function sm.saved_world(pack)
  return setmetatable({ [SAVED_PACK] = pack }, world_mt)
end

-- clauses a text script's `lua <name>` runs
local clauses = {}
function sm.clause(name, fn)
  if type(name) ~= 'string' or not name:match('^[%w_%.]+$') or type(fn) ~= 'function' then
    error('sm.clause("name", function(player) ... end)', 2)
  end
  if clauses[name] then error('sm.clause: "' .. name .. '" is registered twice', 2) end
  clauses[name] = { fn = fn, file = sm.__file or '?' }
end

-- loot tables: { weight, item = n, limited = true, otherwise = n } or { weight, nothing = true }
local tables = {}
sm.loot = {}
function sm.loot.table(name, entries)
  if type(name) ~= 'string' or type(entries) ~= 'table' or #entries == 0 then
    error('sm.loot.table("name", { { weight, item = n }, ... })', 2)
  end
  local total = 0
  for i, e in ipairs(entries) do
    local w = e[1]
    if type(w) ~= 'number' or w < 0 or math.type(w) ~= 'integer' then
      error('sm.loot.table "' .. name .. '": entry ' .. i .. ' needs a whole-number weight first', 2)
    end
    if not e.nothing and type(e.item) ~= 'number' then
      error('sm.loot.table "' .. name .. '": entry ' .. i .. ' needs item = number or nothing = true', 2)
    end
    total = total + w
  end
  if total <= 0 then error('sm.loot.table "' .. name .. '": the weights add up to 0', 2) end
  tables[name] = { entries = entries, total = total }
end
-- the entry a roll picks
function sm.loot.roll(name)
  local t = tables[name]
  if not t then error('no loot table "' .. tostring(name) .. '"', 2) end
  local r = math.random(1, t.total)
  for _, e in ipairs(t.entries) do
    r = r - e[1]
    if r <= 0 then return e end
  end
  return t.entries[#t.entries]
end
-- the item an entry gives: a limited item with no copy free falls to `otherwise`
local function pick(e)
  if e.nothing then return nil end
  local item = e.item
  if e.limited and not op('item_available', item) then item = e.otherwise end
  return item
end
-- rolls `name` for a player: the item (to their pack, or the floor when it's full), or nil
function sm.loot.give(p, name)
  local item = pick(sm.loot.roll(name))
  if item == nil then return nil end
  local where = op('give_item', rawget(p, 'id'), item)
  if where == 'none' then return nil end
  return item, where
end
-- rolls `name` and leaves the item where the monster is
function sm.loot.drop(m, name)
  local item = pick(sm.loot.roll(name))
  if item == nil then return nil end
  if op('drop_item', rawget(m, 'id'), item) then return item end
  return nil
end
function Monster.drop(m, item) return op('drop_item', rawget(m, 'id'), item) end

-- owned monsters (design/pets.md): the engine's part of pets
function Monster.owner(m)
  local id = op('monster_owner', rawget(m, 'id'))
  if id == nil then return nil end
  return player(id)
end
function Monster.set_owner(m, p)
  if p ~= nil and type(p) ~= 'table' then error('m:set_owner(player or nil)', 2) end
  return op('set_owner', rawget(m, 'id'), p and rawget(p, 'id'))
end
function Monster.despawn(m, reason)
  return op('despawn', rawget(m, 'id'), reason ~= nil and tostring(reason) or nil)
end
function Monster.attack(m, target)
  if type(target) ~= 'table' then error('m:attack(monster)', 2) end
  return op('monster_attack', rawget(m, 'id'), rawget(target, 'id'))
end
function Monster.stop(m) op('monster_attack', rawget(m, 'id'), nil) end
function Monster.anger(m, p)
  if type(p) ~= 'table' then error('m:anger(player)', 2) end
  return op('anger', rawget(m, 'id'), rawget(p, 'id'))
end
function Monster.target(m)
  local n = op('monster_target', rawget(m, 'id'))
  if n == nil then return nil end
  return monster(n)
end
function Monster.set_display_name(m, name)
  if name ~= nil and type(name) ~= 'string' then error('m:set_display_name(string or nil)', 2) end
  return op('set_display_name', rawget(m, 'id'), name)
end
local bonus_keys = { 'hp_pct', 'hp', 'damage_pct', 'damage', 'accuracy_pct', 'accuracy', 'ac_pct', 'ac' }
function Monster.set_bonus(m, b)
  if b ~= nil and type(b) ~= 'table' then error('m:set_bonus{ hp_pct, hp, damage_pct, damage, accuracy_pct, accuracy, ac_pct, ac }', 2) end
  local v = {}
  for i, k in ipairs(bonus_keys) do
    local n = b and b[k] or 0
    if math.type(n) ~= 'integer' then error('m:set_bonus: ' .. k .. ' must be a whole number', 2) end
    v[i] = n
  end
  return op('set_bonus', rawget(m, 'id'), table.unpack(v))
end
function Monster.bonus(m)
  local v = op('monster_bonus', rawget(m, 'id'))
  if v == nil then return nil end
  local out = {}
  for i, k in ipairs(bonus_keys) do out[k] = v[i] end
  return out
end
function Monster.pin(m) return op('pin', rawget(m, 'id'), true) end
function Monster.unpin(m) return op('pin', rawget(m, 'id'), false) end
function Monster.level_value(m) return op('monster_get', rawget(m, 'id'), 'level_value') end
function Player.pets(p)
  local out = {}
  for i, n in ipairs(op('player_pets', rawget(p, 'id'))) do out[i] = monster(n) end
  return out
end
function sm.spawn(spec)
  if type(spec) ~= 'table' or type(spec.monster) ~= 'number' or type(spec.owner) ~= 'table' then
    error('sm.spawn{ monster = number, owner = player, map = n, room = n, hp = n }', 2)
  end
  local n = op('spawn', spec.monster, rawget(spec.owner, 'id'), spec.map, spec.room, spec.hp)
  if n == nil then return nil end
  return monster(n)
end
function Player.give(p, item) return op('give_item', rawget(p, 'id'), item) end

-- rooms by map and room number (design/rooms.md)
sm.room = {}
local function room_key(map, room, usage)
  if math.type(map) ~= 'integer' or math.type(room) ~= 'integer' then error(usage, 3) end
end
function sm.room.players(map, room)
  room_key(map, room, 'sm.room.players(map, room)')
  local out = {}
  for i, id in ipairs(op('room_players', map, room)) do out[i] = player(id) end
  return out
end
-- the wild monsters: pets are their owners', not the room's
function sm.room.monsters(map, room)
  room_key(map, room, 'sm.room.monsters(map, room)')
  local out = {}
  for i, n in ipairs(op('room_wild_monsters', map, room)) do out[i] = monster(n) end
  return out
end
local spawn_usage = 'sm.room.spawn(map, room, { group = n, minlevel = n, maxlevel = n, no_delay = true } or { monster = n })'
function sm.room.spawn(map, room, spec)
  room_key(map, room, spawn_usage)
  if type(spec) ~= 'table' then error(spawn_usage, 2) end
  for _, k in ipairs({ 'group', 'minlevel', 'maxlevel', 'monster' }) do
    if spec[k] ~= nil and math.type(spec[k]) ~= 'integer' then
      error('sm.room.spawn: ' .. k .. ' must be a whole number', 2)
    end
  end
  if (spec.monster or 0) == 0 and (spec.maxlevel or 0) <= 0 then
    error('sm.room.spawn: give monster = n, or a level band with maxlevel above 0', 2)
  end
  local n = op('room_spawn', map, room, spec.group or -1, spec.minlevel or 0, spec.maxlevel or 0,
               spec.monster or 0, spec.no_delay and true or false)
  if n == nil then return nil end
  return monster(n)
end
function sm.room.cast(map, room, spell, target)
  local usage = 'sm.room.cast(map, room, spell number, player or monster)'
  room_key(map, room, usage)
  if math.type(spell) ~= 'integer' or type(target) ~= 'table' then error(usage, 2) end
  local mt = getmetatable(target)
  local kind = (mt == player_mt and 'player') or (mt == monster_mt and 'monster') or nil
  if kind == nil then error(usage, 2) end
  return op('room_cast', map, room, spell, kind, rawget(target, 'id'))
end

-- the room's exits as they are now, by direction name
function sm.room.exits(map, room)
  room_key(map, room, 'sm.room.exits(map, room)')
  return op('room_exits', map, room)
end
-- the room's flags by name, each true or false: protected, patrol, owned, specalive,
-- cleanup, entryspell, ganghouse (an empty table for no such room)
function sm.room.flags(map, room)
  room_key(map, room, 'sm.room.flags(map, room)')
  return op('room_flags', map, room)
end
sm.room.directions = { 'north', 'south', 'east', 'west', 'northeast', 'northwest',
                       'southeast', 'southwest', 'up', 'down' }
-- a line to everyone in a room, but those left out (`except`: a player, or a list of two)
function sm.room.tell(map, room, text, colour, opts)
  local usage = 'sm.room.tell(map, room, text, colour or nil, { except = player or { player, player } } or nil)'
  room_key(map, room, usage)
  if text == nil then error(usage, 2) end
  local except = opts and opts.except
  local a, b
  if type(except) == 'table' and getmetatable(except) == player_mt then
    a = rawget(except, 'id')
  elseif type(except) == 'table' then
    if #except > 2 then error('sm.room.tell: except leaves out at most two players', 2) end
    a = except[1] and rawget(except[1], 'id')
    b = except[2] and rawget(except[2], 'id')
  elseif except ~= nil then
    error(usage, 2)
  end
  op('room_tell', map, room, tostring(text), colour, a, b)
end

-- a player to the room, as a teleport takes him: true when he went
function sm.room.move(map, room, p)
  local usage = 'sm.room.move(map, room, player)'
  room_key(map, room, usage)
  if type(p) ~= 'table' or getmetatable(p) ~= player_mt then error(usage, 2) end
  return op('room_move', map, room, rawget(p, 'id'))
end

-- room hooks, filed by event and map: the engine looks a room's map up and checks the rest
local room_hooks = {}
local room_types = {}  -- the room type names, lower case; the engine fills it
local room_events = { before_enter = true, after_enter = true, before_exit = true,
                      after_exit = true, tick = true, before_spawn = true }
local on_usage = 'sm.room.on(event, { map = n or maps = { n, ... }, rooms = { n, ... }, room_type = name, who = "player" or "monster" }, function)'
function sm.room.on(event, filter, fn)
  if not room_events[event] then
    error('sm.room.on: the events are before_enter, after_enter, before_exit, after_exit, tick and before_spawn', 2)
  end
  if type(filter) ~= 'table' or type(fn) ~= 'function' then error(on_usage, 2) end
  local maps = {}
  if filter.map ~= nil then
    if math.type(filter.map) ~= 'integer' then error('sm.room.on: map is a map number', 2) end
    maps[1] = filter.map
  end
  if filter.maps ~= nil then
    if type(filter.maps) ~= 'table' then error('sm.room.on: maps is a list of map numbers', 2) end
    for _, m in ipairs(filter.maps) do
      if math.type(m) ~= 'integer' then error('sm.room.on: maps is a list of map numbers', 2) end
      maps[#maps + 1] = m
    end
  end
  if #maps == 0 then error('sm.room.on: name the map (map = n) or maps (maps = { n, ... })', 2) end
  local rooms = nil
  if filter.rooms ~= nil then
    if type(filter.rooms) ~= 'table' then error('sm.room.on: rooms is a list of room numbers', 2) end
    rooms = {}
    for _, r in ipairs(filter.rooms) do
      if math.type(r) ~= 'integer' then error('sm.room.on: rooms is a list of room numbers', 2) end
      rooms[r] = true
    end
  end
  local room_type = filter.room_type
  if room_type ~= nil and (type(room_type) ~= 'string' or not room_types[room_type:lower()]) then
    error('sm.room.on: no room type "' .. tostring(room_type) .. '"', 2)
  end
  local who = filter.who
  if who ~= nil and who ~= 'player' and who ~= 'monster' then
    error('sm.room.on: who is "player" or "monster"', 2)
  end
  local entry = { fn = fn, file = sm.__file or '?', rooms = rooms, room_type = room_type, who = who }
  local by_map = room_hooks[event]
  if not by_map then by_map = {} room_hooks[event] = by_map end
  for _, m in ipairs(maps) do
    local list = by_map[m]
    if not list then list = {} by_map[m] = list end
    list[#list + 1] = entry
  end
end
-- a room's own hooks (`on = { ... }` in its definition) are hooks on that room
if sm.define and sm.define.room then
  local define_room = sm.define.room
  sm.define.room = function(t)
    define_room(t)
    if type(t) == 'table' and type(t.on) == 'table' then
      -- the room changed, or the new room's number on its map
      local map, room
      if type(t.change) == 'table' then
        map, room = t.change.map, t.change.room
      elseif t.id ~= nil then
        map, room = t.map, sm.id.room(t.id, t.map)
      end
      for event, fn in pairs(t.on) do
        sm.room.on(event, { map = map, rooms = { room } }, fn)
      end
    end
  end
end

local sessions = {}
function sm.session(p)
  local id = type(p) == 'table' and rawget(p, 'id') or p
  local s = sessions[id]
  if not s then s = {} sessions[id] = s end
  return s
end
local function forget(id) sessions[id] = nil end

-- RNG_guard: a pack asks, at load, for scripts' own random stream (design/script-library.md)
local guard = { loading = true, built = false, asked = nil }
function sm.rng_guard(opts)
  local usage = 'sm.rng_guard({ seed = n } or nil), at load'
  if not guard.loading then error('sm.rng_guard: only while the scripts load', 2) end
  if opts ~= nil and type(opts) ~= 'table' then error(usage, 2) end
  local seed = opts and opts.seed
  if seed ~= nil and math.type(seed) ~= 'integer' then error(usage, 2) end
  if not guard.built then return false end
  guard.asked = { seed = seed }
  return true
end
-- the engine's side: before loading, whether the server has RNG_guard built in; after,
-- what was asked for (nil, or { seed = n or nil })
local function guard_built(b) guard.built = b end
local function guard_asked()
  guard.loading = false
  return guard.asked
end

return { hooks = hooks, player = player, monster = monster, forget = forget, commands = commands,
         run_command = run_command, clauses = clauses, room_hooks = room_hooks,
         room_types = room_types, run_after_blow = run_after_blow,
         guard_built = guard_built, guard_asked = guard_asked }
"#;

/// The world lent to one hook call, and the tier the hook runs at.
pub(super) struct EngineHost<'w> {
    pub world: &'w mut World,
    pub tier: Tier,
}

fn arg<T: FromLua>(
    lua: &Lua,
    args: &MultiValue,
    i: usize,
    op: &str,
) -> silvermere_script::mlua::Result<T> {
    let v = args.get(i).cloned().unwrap_or(Value::Nil);
    T::from_lua(v, lua).map_err(|e| {
        silvermere_script::mlua::Error::runtime(format!("{op}: argument {}: {e}", i + 1))
    })
}

fn session_arg(
    lua: &Lua,
    args: &MultiValue,
    op: &str,
) -> silvermere_script::mlua::Result<SessionId> {
    let n: i64 = arg(lua, args, 0, op)?;
    u16::try_from(n)
        .map(SessionId)
        .map_err(|_| silvermere_script::mlua::Error::runtime(format!("{op}: no player {n}")))
}

fn monster_arg(
    lua: &Lua,
    args: &MultiValue,
    op: &str,
) -> silvermere_script::mlua::Result<silvermere_types::ids::ActiveMonsterId> {
    let n: i64 = arg(lua, args, 0, op)?;
    i32::try_from(n)
        .map(silvermere_types::ids::ActiveMonsterId)
        .map_err(|_| silvermere_script::mlua::Error::runtime(format!("{op}: no monster {n}")))
}

/// The room a `sm.room` call names (its first two arguments); `None` when the numbers can't
/// be a room.
fn room_arg(
    lua: &Lua,
    args: &MultiValue,
    op: &str,
) -> silvermere_script::mlua::Result<Option<silvermere_types::ids::RoomKey>> {
    let map: i64 = arg(lua, args, 0, op)?;
    let room: i64 = arg(lua, args, 1, op)?;
    Ok(match (u32::try_from(map), u32::try_from(room)) {
        (Ok(m), Ok(r)) => Some(silvermere_types::ids::RoomKey::new(m, r)),
        _ => None,
    })
}

/// The `sm.room` operations on the room `key` (`None`: numbers that can't be a room). A room
/// the world doesn't have has nobody in it, and nothing spawns or casts there.
fn room_op(
    w: &mut World,
    lua: &Lua,
    op: &str,
    key: Option<silvermere_types::ids::RoomKey>,
    args: &MultiValue,
) -> silvermere_script::mlua::Result<MultiValue> {
    use silvermere_types::ids::{ActiveMonsterId, MonsterNo, SpellNo};
    let none = || -> silvermere_script::mlua::Result<MultiValue> {
        match op {
            "room_players" | "room_wild_monsters" => Vec::<i64>::new().into_lua_multi(lua),
            "room_cast" | "room_move" => false.into_lua_multi(lua),
            "room_exits" | "room_flags" => lua.create_table()?.into_lua_multi(lua),
            _ => ().into_lua_multi(lua),
        }
    };
    let Some(key) = key else {
        return none();
    };
    match op {
        "room_players" => {
            let ids: Vec<i64> = w
                .session_ids()
                .into_iter()
                .filter(|&id| w.is_in_game(id))
                .filter(|&id| {
                    w.session(id)
                        .and_then(|s| s.player())
                        .is_some_and(|p| p.map == key.map && p.room == key.room)
                })
                .map(|id| i64::from(id.0))
                .collect();
            ids.into_lua_multi(lua)
        }
        "room_wild_monsters" => {
            let ids: Vec<i64> = w
                .room_state
                .get(&key)
                .map(|st| {
                    st.monsters
                        .iter()
                        .filter(|n| n.0 != 0 && !crate::monsters::owned::is_owned(w, **n))
                        .map(|n| i64::from(n.0))
                        .collect()
                })
                .unwrap_or_default();
            ids.into_lua_multi(lua)
        }
        "room_spawn" => {
            let group: i64 = arg(lua, args, 2, op)?;
            let minlevel: i64 = arg(lua, args, 3, op)?;
            let maxlevel: i64 = arg(lua, args, 4, op)?;
            let monster: i64 = arg(lua, args, 5, op)?;
            let no_delay: bool = arg(lua, args, 6, op)?;
            let small = |v: i64| i16::try_from(v).ok();
            let (Some(areatype), Some(minlevel), Some(maxlevel), Ok(monnum)) = (
                small(group),
                small(minlevel),
                small(maxlevel),
                i32::try_from(monster),
            ) else {
                return none();
            };
            let req = crate::monsters::generate::Request {
                areatype,
                monnum: MonsterNo(monnum),
                minlevel,
                maxlevel,
                owner: None,
                ally: false,
                force: false,
                reason: crate::monsters::generate::Reason::Script,
            };
            let made = if no_delay {
                crate::monsters::generate::generate_monster_no_delay(w, key, req)
            } else {
                crate::monsters::generate::generate_monster(w, key, req)
            };
            made.map(|n| i64::from(n.0)).into_lua_multi(lua)
        }
        "room_cast" => {
            let spell: i64 = arg(lua, args, 2, op)?;
            let kind: String = arg(lua, args, 3, op)?;
            let id: i64 = arg(lua, args, 4, op)?;
            let Some(spell) = i16::try_from(spell)
                .ok()
                .map(SpellNo)
                .filter(|s| w.spells.contains_key(s))
            else {
                return none();
            };
            match kind.as_str() {
                "player" => {
                    let Some(sid) = u16::try_from(id).ok().map(SessionId) else {
                        return none();
                    };
                    let here = w.is_in_game(sid)
                        && w.session(sid)
                            .and_then(|s| s.player())
                            .is_some_and(|p| p.map == key.map && p.room == key.room);
                    if !here {
                        return none();
                    }
                    crate::spells::room::room_cast_on_user(w, sid, spell);
                }
                _ => {
                    let Some(mon) = i32::try_from(id).ok().map(ActiveMonsterId) else {
                        return none();
                    };
                    let here = w
                        .room_state
                        .get(&key)
                        .is_some_and(|st| st.monsters.contains(&mon));
                    if !here {
                        return none();
                    }
                    crate::spells::room::room_cast_on_monster(w, mon, spell);
                }
            }
            true.into_lua_multi(lua)
        }
        "room_exits" => room_exits(w, lua, key)?.into_lua_multi(lua),
        "room_flags" => {
            use silvermere_types::flags::RoomFlags;
            let Some(flags) = w.room(key).map(|r| r.flags) else {
                return none();
            };
            let t = lua.create_table()?;
            for (name, f) in [
                ("protected", RoomFlags::PROTECTED),
                ("patrol", RoomFlags::PATROL),
                ("owned", RoomFlags::OWNED),
                ("specalive", RoomFlags::SPECALIVE),
                ("cleanup", RoomFlags::CLEANUP),
                ("entryspell", RoomFlags::ENTRYSPELL),
                ("ganghouse", RoomFlags::GANGHOUSE),
            ] {
                t.set(name, flags.contains(f))?;
            }
            t.into_lua_multi(lua)
        }
        "room_tell" => {
            let text: String = arg(lua, args, 2, op)?;
            let colour: Option<String> = arg(lua, args, 3, op)?;
            let msg = coloured_text(colour.as_deref(), text)
                .map_err(silvermere_script::mlua::Error::runtime)?;
            let except = |i: usize| -> silvermere_script::mlua::Result<Option<SessionId>> {
                let id: Option<i64> = arg(lua, args, i, op)?;
                Ok(id.and_then(|n| u16::try_from(n).ok()).map(SessionId))
            };
            let leave_out = [except(4)?, except(5)?];
            tell_room(
                w,
                key,
                leave_out,
                Noise::Always,
                TellBlind::All,
                false,
                None,
                &msg,
            );
            ().into_lua_multi(lua)
        }
        "room_move" => {
            if w.room_hooks.before > 0 {
                return Err(silvermere_script::mlua::Error::runtime(
                    "sm.room.move: not in a before_enter or before_exit hook: refuse the move there, or move the player from after_enter",
                ));
            }
            let id: i64 = arg(lua, args, 2, op)?;
            let Some(sid) = u16::try_from(id).ok().map(SessionId) else {
                return none();
            };
            if !w.is_in_game(sid) || w.room(key).is_none() {
                return none();
            }
            let before = w.session(sid).and_then(|s| s.room_key());
            // as a teleport moves him: the one he drags let go, his followers stopped
            crate::movement::move_user::stop_dragging(w, sid);
            crate::party::stop_following_all(w, sid);
            crate::movement::move_user::set_user_location(w, sid, key, false);
            let after = w.session(sid).and_then(|s| s.room_key());
            if after == before || after != Some(key) {
                return false.into_lua_multi(lua);
            }
            crate::movement::exits::show_room(w, sid);
            true.into_lua_multi(lua)
        }
        _ => none(),
    }
}

/// The exits of the room `key` as they are now, for `sm.room.exits`: a table by direction
/// name of `{ map, room, kind, open, locked }`. A direction with no exit is left out. `kind`
/// is the exit type's name in lower case, words joined by `_` (`door`, `map_change`); `open`
/// is false for a shut or locked door, gate or keyed exit, `locked` true for a locked one.
fn room_exits(
    w: &World,
    lua: &Lua,
    key: silvermere_types::ids::RoomKey,
) -> silvermere_script::mlua::Result<silvermere_script::mlua::Table> {
    use silvermere_types::enums::Direction;
    use silvermere_types::records::{ExitParams, Lock};
    let t = lua.create_table()?;
    let Some(exits) = crate::movement::exits::live_exits(w, key) else {
        return Ok(t);
    };
    for dir in Direction::COMPASS {
        let exit = exits[usize::from(dir.code())];
        if exit.target.0 == 0 {
            continue;
        }
        let params = exit.params();
        let map = match params {
            ExitParams::MapChange { map } => map,
            _ => key.map,
        };
        let lock = match params {
            ExitParams::Door(d) | ExitParams::Gate(d) => Some(d.lock),
            ExitParams::Key(k) => Some(k.lock),
            _ => None,
        };
        let kind = exit
            .kind
            .name()
            .unwrap_or("unknown")
            .to_ascii_lowercase()
            .replace(' ', "_");
        let e = lua.create_table()?;
        e.set("map", i64::from(map.0))?;
        e.set("room", i64::from(exit.target.0))?;
        e.set("kind", kind)?;
        e.set("open", lock.is_none_or(|l| l == Lock::Open))?;
        e.set("locked", lock == Some(Lock::Locked))?;
        t.set(direction_name(dir), e)?;
    }
    Ok(t)
}

/// The direction a walk names: `north`, `n`, ..., `up`, `down`. `None`: no such direction.
fn direction(name: &str) -> Option<silvermere_types::enums::Direction> {
    use silvermere_types::enums::Direction;
    Some(match name.to_ascii_lowercase().as_str() {
        "north" | "n" => Direction::North,
        "south" | "s" => Direction::South,
        "east" | "e" => Direction::East,
        "west" | "w" => Direction::West,
        "northeast" | "ne" => Direction::NorthEast,
        "northwest" | "nw" => Direction::NorthWest,
        "southeast" | "se" => Direction::SouthEast,
        "southwest" | "sw" => Direction::SouthWest,
        "up" | "u" => Direction::Up,
        "down" | "d" => Direction::Down,
        _ => return None,
    })
}

/// A direction's name as scripts spell it: `north` ... `southwest`, `up`, `down`.
pub(crate) fn direction_name(dir: silvermere_types::enums::Direction) -> &'static str {
    use silvermere_types::enums::Direction;
    match dir {
        Direction::North => "north",
        Direction::South => "south",
        Direction::East => "east",
        Direction::West => "west",
        Direction::NorthEast => "northeast",
        Direction::NorthWest => "northwest",
        Direction::SouthEast => "southeast",
        Direction::SouthWest => "southwest",
        Direction::Up => "up",
        Direction::Down => "down",
        _ => "none",
    }
}

/// The lowest tier an operation may run at: reading and telling are allowed in any hook.
/// A script's line in `colour` (`p:tell(text, colour)`, `p:say_room(text, colour)`): none, or red, yellow, green, cyan
/// or white. Any other name is an error, so a misspelt colour is found at once.
fn coloured_text(colour: Option<&str>, text: String) -> Result<Msg, String> {
    Ok(match colour {
        None => Msg::ScriptText { text },
        Some("red") => Msg::ScriptTextRed { text },
        Some("yellow") => Msg::ScriptTextYellow { text },
        Some("green") => Msg::ScriptTextGreen { text },
        Some("cyan") => Msg::ScriptTextCyan { text },
        Some("white") => Msg::ScriptTextWhite { text },
        Some(other) => {
            return Err(format!(
                "tell: no colour '{other}' (red, yellow, green, cyan or white)"
            ));
        }
    })
}

fn tier_needed(op: &str) -> Tier {
    match op {
        "player_get" | "players" | "tell" | "say_room" | "saved_get" | "saved_keys"
        | "saved_world_get" | "saved_world_keys" | "wearing" | "carried"
        | "item_get" | "item_has_tag" | "monster_get" | "get_mod" | "room_monsters"
        | "monster_owner" | "player_pets" | "monster_target" | "monster_bonus"
        | "room_players" | "room_wild_monsters" | "room_exits" | "room_flags" | "room_tell"
        // short effects a blow may leave
        | "knock_down" | "stun" | "queue_counter" | "script_tier" | "after_blow"
        | "script_warn" | "debug_write" | "now" => Tier::Blow,
        "spell_get" | "item_available" | "spell_rounds" | "monster_resist" | "book" => Tier::Blow,
        "give_item" | "drop_item" => Tier::Action,
        "monster_heal" | "monster_walk" | "player_walk" | "player_heal" | "add_mana" | "spend_mana"
        | "monster_add_spell" => Tier::Action,
        "damage" | "extra_blow" => Tier::Action,
        "set_mod" => Tier::Action,
        // owned monsters come and go
        "set_owner" | "despawn" | "spawn" | "pin" | "monster_attack" | "anger" | "set_display_name"
        | "set_bonus" | "room_spawn" | "room_cast" | "room_move" => {
            Tier::Action
        }
        // a saved value is a database write: not on every blow
        "saved_set" | "saved_world_set" => Tier::Action,
        _ => Tier::Event,
    }
}

const fn rank(t: Tier) -> u8 {
    match t {
        Tier::Blow => 0,
        Tier::Action => 1,
        Tier::Event => 2,
        Tier::Load => 3,
    }
}

impl Host for EngineHost<'_> {
    fn rng(&mut self) -> &mut dyn Rng {
        &mut self.world.rng
    }

    fn op(
        &mut self,
        lua: &Lua,
        op: &str,
        args: MultiValue,
    ) -> silvermere_script::mlua::Result<MultiValue> {
        if rank(tier_needed(op)) > rank(self.tier) {
            return Err(silvermere_script::mlua::Error::runtime(format!(
                "`{op}` isn't allowed in a {:?} hook",
                self.tier
            )));
        }
        let w = &mut *self.world;
        match op {
            "debug_write" => {
                let name: String = arg(lua, &args, 0, op)?;
                let line: String = arg(lua, &args, 1, op)?;
                if !super::valid_debug_name(&name) {
                    return Err(silvermere_script::mlua::Error::runtime(format!(
                        "sm.debug_write: `{name}` isn't a file name: 1-48 lower-case letters, digits, _ and -"
                    )));
                }
                let Some(sink) = &w.script_debug else {
                    return false.into_lua_multi(lua);
                };
                let scope = silvermere_script::define::script_pack(lua)
                    .unwrap_or_else(|| "scripts".to_string());
                // each line starts with the time it was written, UTC
                let stamp = jiff::Timestamp::from_second(w.wall)
                    .map(|t| t.to_string())
                    .unwrap_or_default();
                let ok = match sink.append(&scope, &name, &format!("{stamp} {line}")) {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!(target: "silvermere::script", scope, name, "debug file not written: {e}");
                        false
                    }
                };
                ok.into_lua_multi(lua)
            }
            "now" => w.wall.into_lua_multi(lua),
            "script_warn" => {
                let file: String = arg(lua, &args, 0, op)?;
                let text: String = arg(lua, &args, 1, op)?;
                tracing::warn!(target: "silvermere::script", file, "pack event subscriber failed: {text}");
                ().into_lua_multi(lua)
            }
            "player_get" => {
                let id = session_arg(lua, &args, op)?;
                let key: String = arg(lua, &args, 1, op)?;
                player_field(w, lua, id, &key)?.into_lua_multi(lua)
            }
            "players" => {
                let ids: Vec<i64> = w
                    .session_ids()
                    .into_iter()
                    .filter(|&id| w.is_in_game(id))
                    .map(|id| i64::from(id.0))
                    .collect();
                ids.into_lua_multi(lua)
            }
            "tell" => {
                let id = session_arg(lua, &args, op)?;
                let text: String = arg(lua, &args, 1, op)?;
                let colour: Option<String> = arg(lua, &args, 2, op)?;
                let msg = coloured_text(colour.as_deref(), text)
                    .map_err(silvermere_script::mlua::Error::runtime)?;
                // a line between commands (a hook in a fight) starts on its own line, as
                // the game's own do: the prompt waiting before it is cleared first
                if let Some(s) = w.session_mut(id)
                    && s.output.ends_with_prompt()
                {
                    s.output.push(Msg::Clrline);
                }
                tell_user(w, id, msg);
                ().into_lua_multi(lua)
            }
            "say_room" => {
                let id = session_arg(lua, &args, op)?;
                let text: String = arg(lua, &args, 1, op)?;
                // a colour as `p:tell`'s
                let colour: Option<String> = arg(lua, &args, 2, op)?;
                let msg = coloured_text(colour.as_deref(), text)
                    .map_err(silvermere_script::mlua::Error::runtime)?;
                if let Some(p) = w.session(id).and_then(|s| s.player()) {
                    let room = silvermere_types::ids::RoomKey {
                        map: p.map,
                        room: p.room,
                    };
                    tell_room(
                        w,
                        room,
                        [Some(id), None],
                        Noise::Always,
                        TellBlind::All,
                        false,
                        None,
                        &msg,
                    );
                }
                ().into_lua_multi(lua)
            }
            "wearing" => {
                let id = session_arg(lua, &args, op)?;
                let loc: String = arg(lua, &args, 1, op)?;
                let Some(want) = worn_location(&loc) else {
                    return Err(silvermere_script::mlua::Error::runtime(format!(
                        "wearing: no worn location `{loc}`"
                    )));
                };
                let found = w.session(id).and_then(|s| s.player()).and_then(|p| {
                    p.worn
                        .iter()
                        .copied()
                        .filter(|n| n.0 != 0)
                        .find(|n| w.items.get(n).is_some_and(|i| i.worn == want))
                });
                found.map(|n| i64::from(n.0)).into_lua_multi(lua)
            }
            "carried" => {
                let id = session_arg(lua, &args, op)?;
                let items: Vec<i64> = w
                    .session(id)
                    .and_then(|s| s.player())
                    .map(|p| p.items.iter().map(|n| i64::from(n.0)).collect())
                    .unwrap_or_default();
                items.into_lua_multi(lua)
            }
            "item_get" => {
                let n: i64 = arg(lua, &args, 0, op)?;
                let key: String = arg(lua, &args, 1, op)?;
                item_field(w, lua, n, &key)?.into_lua_multi(lua)
            }
            "item_has_tag" => {
                let n: i64 = arg(lua, &args, 0, op)?;
                let tag: String = arg(lua, &args, 1, op)?;
                let has = super::host().is_some_and(|h| {
                    h.tags
                        .get(&(silvermere_script::Kind::Item, n))
                        .is_some_and(|t| t.contains(&tag))
                });
                has.into_lua_multi(lua)
            }
            "knock_down" | "stun" => {
                let n = monster_arg(lua, &args, op)?;
                let rounds: i64 = arg(lua, &args, 1, op)?;
                let rounds = rounds.clamp(1, 100) as i16;
                if op == "stun" {
                    super::combat::stun(w, n, rounds);
                } else {
                    super::combat::knock_down(w, n, rounds);
                }
                ().into_lua_multi(lua)
            }
            "spell_rounds" => {
                let id = session_arg(lua, &args, op)?;
                let n: i64 = arg(lua, &args, 1, op)?;
                let rounds = i16::try_from(n).ok().and_then(|n| {
                    let p = crate::combat::player(w, id)?;
                    let i = p.spells.iter().position(|s| s.0 == n && n != 0)?;
                    Some(i64::from(p.spellrnds[i]))
                });
                rounds.into_lua_multi(lua)
            }
            "book" => {
                let id = session_arg(lua, &args, op)?;
                let rows = lua.create_table()?;
                let Some(book) = crate::display::spells::sorted_book(w, id) else {
                    return (rows, false).into_lua_multi(lua);
                };
                for n in book {
                    let Some(spl) = w.spells.get(&n) else {
                        continue;
                    };
                    let row = lua.create_table()?;
                    row.set("spell", i64::from(n.0))?;
                    row.set("level", i64::from(spl.level))?;
                    row.set("cost", i64::from(spl.mana))?;
                    row.set("short", spl.shortnm.as_str())?;
                    row.set("name", spl.name.as_str())?;
                    rows.push(row)?;
                }
                let kai = crate::combat::player(w, id)
                    .and_then(|p| w.classes.get(&p.class))
                    .is_some_and(|c| c.magery == silvermere_types::enums::Magery::Kai);
                (rows, kai).into_lua_multi(lua)
            }
            "player_heal" => {
                let id = session_arg(lua, &args, op)?;
                let amount: i64 = arg(lua, &args, 1, op)?;
                let amount = amount.clamp(0, i64::from(i16::MAX)) as i16;
                let Some(p) = crate::combat::player_mut(w, id) else {
                    return 0.into_lua_multi(lua);
                };
                // a player at 0 hit points or below is dying or dead: no script brings
                // them back
                if p.hp <= 0 {
                    return 0.into_lua_multi(lua);
                }
                let before = p.hp;
                if p.hp < p.maxhp {
                    p.hp = p.hp.saturating_add(amount).min(p.maxhp);
                }
                i64::from(p.hp - before).into_lua_multi(lua)
            }
            "add_mana" => {
                let id = session_arg(lua, &args, op)?;
                let amount: i64 = arg(lua, &args, 1, op)?;
                let amount = amount.clamp(0, i64::from(i16::MAX)) as i16;
                let Some(p) = crate::combat::player_mut(w, id) else {
                    return 0.into_lua_multi(lua);
                };
                let before = p.mana;
                let max = i16::try_from(p.maxmana).unwrap_or(i16::MAX);
                if p.mana < max {
                    p.mana = p.mana.saturating_add(amount).min(max);
                }
                i64::from(p.mana - before).into_lua_multi(lua)
            }
            "spend_mana" => {
                let id = session_arg(lua, &args, op)?;
                let amount: i64 = arg(lua, &args, 1, op)?;
                let Some(p) = crate::combat::player_mut(w, id) else {
                    return false.into_lua_multi(lua);
                };
                let Ok(amount) = i16::try_from(amount) else {
                    return false.into_lua_multi(lua);
                };
                if p.mana < amount {
                    return false.into_lua_multi(lua);
                }
                p.mana -= amount;
                true.into_lua_multi(lua)
            }
            "monster_add_spell" => {
                let n = monster_arg(lua, &args, op)?;
                let spell: i64 = arg(lua, &args, 1, op)?;
                let rounds: i64 = arg(lua, &args, 2, op)?;
                let value: Option<i64> = arg(lua, &args, 3, op)?;
                let Some(spl) = i16::try_from(spell)
                    .ok()
                    .and_then(|s| w.spells.get(&silvermere_types::ids::SpellNo(s)))
                else {
                    return Err(silvermere_script::mlua::Error::runtime(format!(
                        "add_spell: no spell {spell}"
                    )));
                };
                let (number, maxval) = (spl.number, spl.maxval);
                let value = value.map_or(i32::from(maxval), |v| {
                    v.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i32
                });
                let rounds = rounds.clamp(1, i64::from(i16::MAX)) as i32;
                w.active_monsters.touch(n);
                let Some(m) = w.active_monsters.peek_mut(n) else {
                    return false.into_lua_multi(lua);
                };
                let out = silvermere_rules::spells::add_spell_to_monster(
                    &mut m.spells,
                    number,
                    rounds,
                    value,
                );
                w.active_monsters.mark_dirty(n);
                out.is_success().into_lua_multi(lua)
            }
            "monster_resist" => {
                let n = monster_arg(lua, &args, op)?;
                let element: String = arg(lua, &args, 1, op)?;
                super::combat::monster_resist(w, n, &element)
                    .map_err(silvermere_script::mlua::Error::runtime)?
                    .into_lua_multi(lua)
            }
            "script_tier" => match self.tier {
                Tier::Blow => "blow",
                Tier::Action => "action",
                Tier::Event => "event",
                Tier::Load => "load",
            }
            .into_lua_multi(lua),
            "after_blow" => {
                w.script_after_blow += 1;
                ().into_lua_multi(lua)
            }
            "player_walk" => {
                let id = session_arg(lua, &args, op)?;
                let dir: String = arg(lua, &args, 1, op)?;
                if w.room_hooks.before > 0 {
                    return Err(silvermere_script::mlua::Error::runtime(
                        "p:walk: not in a before_enter or before_exit hook: refuse the move there, or walk the player from after_enter",
                    ));
                }
                let Some(one) = direction(&dir) else {
                    return Err(silvermere_script::mlua::Error::runtime(format!(
                        "p:walk: no direction `{dir}`"
                    )));
                };
                match crate::commands::movement::script_walk(w, id, one) {
                    Ok(d) => (true, direction_name(d)).into_lua_multi(lua),
                    Err(why) => (false, why).into_lua_multi(lua),
                }
            }
            "monster_walk" => {
                let n = monster_arg(lua, &args, op)?;
                let dir: String = arg(lua, &args, 1, op)?;
                let opts = crate::monsters::move_monster::WalkOpts {
                    forced: arg(lua, &args, 2, op)?,
                    quiet: arg(lua, &args, 3, op)?,
                    followers: arg(lua, &args, 4, op)?,
                };
                // the directions, space-separated, tried in order
                let mut dirs = vec![];
                for name in dir.split_whitespace() {
                    let Some(d) = direction(name) else {
                        return Err(silvermere_script::mlua::Error::runtime(format!(
                            "m:walk: no direction `{name}`"
                        )));
                    };
                    dirs.push(d);
                }
                match crate::monsters::move_monster::walk_monster(w, n, &dirs, opts) {
                    Ok(d) => (true, direction_name(d)).into_lua_multi(lua),
                    Err(why) => (false, why.word()).into_lua_multi(lua),
                }
            }
            "monster_heal" => {
                let n = monster_arg(lua, &args, op)?;
                let amount: i64 = arg(lua, &args, 1, op)?;
                let amount = amount.clamp(0, i64::from(i16::MAX)) as i16;
                let Some(m) = w.active_monsters.peek_mut(n) else {
                    return 0.into_lua_multi(lua);
                };
                let before = m.hp;
                if m.hp < m.maxhp {
                    m.hp = m.hp.saturating_add(amount).min(m.maxhp);
                }
                let healed = i64::from(m.hp - before);
                if healed > 0 {
                    w.active_monsters.mark_dirty(n);
                }
                healed.into_lua_multi(lua)
            }
            "damage" => {
                let n = monster_arg(lua, &args, op)?;
                let amount: i64 = arg(lua, &args, 1, op)?;
                let element: Option<String> = arg(lua, &args, 2, op)?;
                let by: Option<i64> = arg(lua, &args, 3, op)?;
                let by = by.and_then(|b| u16::try_from(b).ok()).map(SessionId);
                let armour: Option<bool> = arg(lua, &args, 4, op)?;
                let amount = amount.clamp(0, i64::from(i16::MAX)) as i32;
                let (dealt, killed) = super::combat::damage_monster(
                    w,
                    n,
                    amount,
                    element.as_deref(),
                    by,
                    armour.unwrap_or(false),
                )
                .map_err(silvermere_script::mlua::Error::runtime)?;
                (dealt, killed).into_lua_multi(lua)
            }
            "extra_blow" | "queue_counter" => {
                let id = session_arg(lua, &args, op)?;
                let target: i64 = arg(lua, &args, 1, op)?;
                let mon = i32::try_from(target)
                    .map(silvermere_types::ids::ActiveMonsterId)
                    .map_err(|_| {
                        silvermere_script::mlua::Error::runtime(format!(
                            "{op}: no monster {target}"
                        ))
                    })?;
                let weapon: Option<i64> = arg(lua, &args, 2, op)?;
                let num = |i: usize| -> silvermere_script::mlua::Result<i32> {
                    let v: i64 = arg(lua, &args, i, op)?;
                    Ok(v.clamp(-1000, 1000) as i32)
                };
                let opts = super::combat::BlowOpts {
                    weapon: weapon
                        .and_then(|n| i32::try_from(n).ok())
                        .map(silvermere_types::ids::ItemNo),
                    hit_pct: num(3)?,
                    damage_pct: num(4)?,
                    crit_add: num(5)?,
                    dealt_pct: num(6)?.clamp(0, 100),
                };
                if op == "queue_counter" {
                    super::combat::queue_counter(w, id, mon, opts);
                    return ().into_lua_multi(lua);
                }
                let done = super::combat::extra_blow(w, id, mon, opts);
                // what the blow's hooks handed to sm.after_blow runs before the script goes on
                super::run_after_blow(w);
                match done {
                    Some(d) => (d.outcome, d.damage, d.killed, d.critical).into_lua_multi(lua),
                    None => ("none", 0, false, false).into_lua_multi(lua),
                }
            }
            "item_available" => {
                let n: i64 = arg(lua, &args, 0, op)?;
                let free = i32::try_from(n)
                    .ok()
                    .and_then(|n| w.items.get(&silvermere_types::ids::ItemNo(n)))
                    .is_some_and(|i| i.limit == 0 || i.active < i.limit);
                free.into_lua_multi(lua)
            }
            "give_item" => {
                let id = session_arg(lua, &args, op)?;
                let n: i64 = arg(lua, &args, 1, op)?;
                let Ok(item) = i32::try_from(n).map(silvermere_types::ids::ItemNo) else {
                    return "none".into_lua_multi(lua);
                };
                let Some(charges) = w.items.get(&item).map(|i| i.charges) else {
                    return "none".into_lua_multi(lua);
                };
                // as `giveitem` does: the pack, else the floor; a limited item with no copy
                // free goes nowhere
                if crate::items::inventory::add_item_to_inventory(w, id, item, -2) {
                    return "pack".into_lua_multi(lua);
                }
                let room = w.session(id).and_then(|s| s.player()).map(|p| {
                    silvermere_types::ids::RoomKey {
                        map: p.map,
                        room: p.room,
                    }
                });
                let placed = room.is_some_and(|r| {
                    crate::items::room_items::add_item_to_room(w, r, item, false, charges).is_some()
                });
                if placed { "floor" } else { "none" }.into_lua_multi(lua)
            }
            "drop_item" => {
                let mon = monster_arg(lua, &args, op)?;
                let n: i64 = arg(lua, &args, 1, op)?;
                let Ok(item) = i32::try_from(n).map(silvermere_types::ids::ItemNo) else {
                    return false.into_lua_multi(lua);
                };
                let Some(m) = w.active_monsters.peek(mon) else {
                    return false.into_lua_multi(lua);
                };
                let room = silvermere_types::ids::RoomKey {
                    map: m.map,
                    room: m.room,
                };
                let Some(charges) = w.items.get(&item).map(|i| i.charges) else {
                    return false.into_lua_multi(lua);
                };
                crate::items::room_items::add_item_to_room(w, room, item, false, charges)
                    .is_some()
                    .into_lua_multi(lua)
            }
            "spell_get" => {
                let n: i64 = arg(lua, &args, 0, op)?;
                let key: String = arg(lua, &args, 1, op)?;
                spell_field(w, lua, n, &key)?.into_lua_multi(lua)
            }
            "room_monsters" => {
                let id = session_arg(lua, &args, op)?;
                let ids: Vec<i64> = w
                    .session(id)
                    .and_then(|s| s.player())
                    .map(|p| silvermere_types::ids::RoomKey {
                        map: p.map,
                        room: p.room,
                    })
                    .and_then(|k| w.room_state.get(&k))
                    .map(|st| {
                        st.monsters
                            .iter()
                            .filter(|n| n.0 != 0)
                            .map(|n| i64::from(n.0))
                            .collect()
                    })
                    .unwrap_or_default();
                ids.into_lua_multi(lua)
            }
            "room_players" | "room_wild_monsters" | "room_spawn" | "room_cast" | "room_move"
            | "room_exits" | "room_flags" | "room_tell" => {
                let key = room_arg(lua, &args, op)?;
                room_op(w, lua, op, key, &args)
            }
            "monster_get" => {
                let n: i64 = arg(lua, &args, 0, op)?;
                let key: String = arg(lua, &args, 1, op)?;
                monster_field(w, lua, n, &key)?.into_lua_multi(lua)
            }
            "monster_owner" => {
                let mon = monster_arg(lua, &args, op)?;
                crate::monsters::owned::owner_session(w, mon)
                    .map(|s| i64::from(s.0))
                    .into_lua_multi(lua)
            }
            "player_pets" => {
                let id = session_arg(lua, &args, op)?;
                let ids: Vec<i64> = crate::monsters::owned::owned_by(w, id)
                    .into_iter()
                    .map(|n| i64::from(n.0))
                    .collect();
                ids.into_lua_multi(lua)
            }
            "set_owner" => {
                let mon = monster_arg(lua, &args, op)?;
                let owner: Option<i64> = arg(lua, &args, 1, op)?;
                let owner = match owner {
                    None => None,
                    Some(n) => match u16::try_from(n) {
                        Ok(n) => Some(SessionId(n)),
                        Err(_) => return false.into_lua_multi(lua),
                    },
                };
                crate::monsters::owned::set_owner(w, mon, owner).into_lua_multi(lua)
            }
            "monster_attack" => {
                let mon = monster_arg(lua, &args, op)?;
                let target: Option<i64> = arg(lua, &args, 1, op)?;
                match target {
                    None => {
                        crate::monsters::owned::stop(w, mon);
                        true.into_lua_multi(lua)
                    }
                    Some(t) => match i32::try_from(t) {
                        Ok(t) => crate::monsters::owned::set_target(
                            w,
                            mon,
                            silvermere_types::ids::ActiveMonsterId(t),
                        )
                        .into_lua_multi(lua),
                        Err(_) => false.into_lua_multi(lua),
                    },
                }
            }
            "monster_target" => {
                let mon = monster_arg(lua, &args, op)?;
                crate::monsters::owned::target_of(w, mon)
                    .map(|n| i64::from(n.0))
                    .into_lua_multi(lua)
            }
            "set_bonus" => {
                let mon = monster_arg(lua, &args, op)?;
                let mut v = [0i32; 8];
                for (i, slot) in v.iter_mut().enumerate() {
                    let n: i64 = arg(lua, &args, i + 1, op)?;
                    *slot = n.clamp(-1_000_000, 1_000_000) as i32;
                }
                let [
                    hp_pct,
                    hp,
                    damage_pct,
                    damage,
                    accuracy_pct,
                    accuracy,
                    ac_pct,
                    ac,
                ] = v;
                let bonus = crate::monsters::bonus::MonsterBonus {
                    hp_pct,
                    hp,
                    damage_pct,
                    damage,
                    accuracy_pct,
                    accuracy,
                    ac_pct,
                    ac,
                };
                crate::monsters::bonus::set_bonus(w, mon, bonus).into_lua_multi(lua)
            }
            "monster_bonus" => {
                let mon = monster_arg(lua, &args, op)?;
                if w.active_monsters.peek(mon).is_none() {
                    return Value::Nil.into_lua_multi(lua);
                }
                let b = crate::monsters::bonus::bonus_of(w, mon);
                vec![
                    b.hp_pct,
                    b.hp,
                    b.damage_pct,
                    b.damage,
                    b.accuracy_pct,
                    b.accuracy,
                    b.ac_pct,
                    b.ac,
                ]
                .into_lua_multi(lua)
            }
            "anger" => {
                let mon = monster_arg(lua, &args, op)?;
                let n: i64 = arg(lua, &args, 1, op)?;
                match u16::try_from(n) {
                    Ok(n) => crate::combat::attack::anger(w, mon, SessionId(n)).into_lua_multi(lua),
                    Err(_) => false.into_lua_multi(lua),
                }
            }
            "set_display_name" => {
                let mon = monster_arg(lua, &args, op)?;
                let name: Option<String> = arg(lua, &args, 1, op)?;
                crate::monsters::owned::set_display_name(w, mon, name.as_deref())
                    .into_lua_multi(lua)
            }
            "pin" => {
                let mon = monster_arg(lua, &args, op)?;
                let on: bool = arg(lua, &args, 1, op)?;
                if w.active_monsters.peek(mon).is_none() {
                    return false.into_lua_multi(lua);
                }
                if on {
                    w.active_monsters.pin(mon);
                } else {
                    w.active_monsters.unpin(mon);
                }
                true.into_lua_multi(lua)
            }
            "despawn" => {
                let mon = monster_arg(lua, &args, op)?;
                let reason: Option<String> = arg(lua, &args, 1, op)?;
                let gone = crate::monsters::owned::despawn(w, mon);
                if gone {
                    tracing::debug!(
                        target: "silvermere::script",
                        monster = mon.0,
                        reason = reason.as_deref().unwrap_or(""),
                        "monster despawned"
                    );
                }
                gone.into_lua_multi(lua)
            }
            "spawn" => {
                let kind: i64 = arg(lua, &args, 0, op)?;
                let owner = {
                    let n: i64 = arg(lua, &args, 1, op)?;
                    u16::try_from(n).map(SessionId).map_err(|_| {
                        silvermere_script::mlua::Error::runtime(format!("{op}: no player {n}"))
                    })?
                };
                let map: Option<i64> = arg(lua, &args, 2, op)?;
                let room: Option<i64> = arg(lua, &args, 3, op)?;
                let hp: Option<i64> = arg(lua, &args, 4, op)?;
                // the owner's room unless told otherwise
                let Some(here) = w.session(owner).and_then(|s| s.player()).map(|p| {
                    silvermere_types::ids::RoomKey {
                        map: p.map,
                        room: p.room,
                    }
                }) else {
                    return ().into_lua_multi(lua);
                };
                let key = match (
                    map.map(u32::try_from).transpose(),
                    room.map(u32::try_from).transpose(),
                ) {
                    (Ok(m), Ok(r)) => silvermere_types::ids::RoomKey {
                        map: m.map_or(here.map, silvermere_types::ids::MapId),
                        room: r.map_or(here.room, silvermere_types::ids::RoomId),
                    },
                    _ => return ().into_lua_multi(lua),
                };
                let Ok(kind) = i32::try_from(kind).map(silvermere_types::ids::MonsterNo) else {
                    return ().into_lua_multi(lua);
                };
                let hp = hp.map(|h| h.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
                crate::monsters::owned::spawn_owned(w, kind, key, owner, hp)
                    .map(|n| i64::from(n.0))
                    .into_lua_multi(lua)
            }
            "get_mod" | "set_mod" => {
                let id = session_arg(lua, &args, op)?;
                let name: String = arg(lua, &args, 1, op)?;
                let Some(userid) = w
                    .session(id)
                    .and_then(|s| s.player())
                    .map(|p| p.userid.clone())
                else {
                    return ().into_lua_multi(lua);
                };
                if op == "get_mod" {
                    let m = w.script_mods.get(&userid).copied().unwrap_or_default();
                    return match name.as_str() {
                        "resist" => m.resist.into_lua_multi(lua),
                        _ => Err(silvermere_script::mlua::Error::runtime(format!(
                            "no character modifier `{name}`"
                        ))),
                    };
                }
                let value: i64 = arg(lua, &args, 2, op)?;
                let value = value.clamp(-100, 100) as i32;
                let m = w.script_mods.entry(userid.clone()).or_default();
                match name.as_str() {
                    "resist" => m.resist = value,
                    _ => {
                        return Err(silvermere_script::mlua::Error::runtime(format!(
                            "no character modifier `{name}`"
                        )));
                    }
                }
                if *m == crate::world::ScriptMods::default() {
                    w.script_mods.remove(&userid);
                }
                ().into_lua_multi(lua)
            }
            "saved_get" => {
                let id = session_arg(lua, &args, op)?;
                let key = SavedKey::new(lua, &args, op)?;
                let Some(account) = account_of(w, id) else {
                    return ().into_lua_multi(lua);
                };
                let mut value = w
                    .script_state
                    .get(&account)
                    .and_then(|m| m.get(&key.stored))
                    .cloned();
                if value.is_none() && key.takes_over(w, account) {
                    value = take_over_saved(w, account, &key);
                }
                match value {
                    Some(text) => silvermere_script::saved::decode(lua, &text)?.into_lua_multi(lua),
                    None => ().into_lua_multi(lua),
                }
            }
            "saved_keys" => {
                let id = session_arg(lua, &args, op)?;
                let scope = saved_scope(lua, &args, 1, op)?;
                let keys: Vec<String> = account_of(w, id)
                    .and_then(|a| w.script_state.get(&a))
                    .map(|m| m.keys().filter_map(|k| scoped_key(&scope, k)).collect())
                    .unwrap_or_default();
                keys.into_lua_multi(lua)
            }
            "saved_set" => {
                let id = session_arg(lua, &args, op)?;
                let key = SavedKey::new(lua, &args, op)?;
                if !key.own {
                    return Err(silvermere_script::mlua::Error::runtime(format!(
                        "sm.saved: pack `{}`'s values can only be read by other scripts",
                        key.pack.as_deref().unwrap_or("")
                    )));
                }
                let raw = args.get(2).cloned().unwrap_or(Value::Nil);
                let limits = w.script_store_limits;
                let value = silvermere_script::saved::encode(&raw, limits.value).map_err(|e| {
                    silvermere_script::mlua::Error::runtime(format!("sm.saved: {}: {e}", key.bare))
                })?;
                let Some(account) = account_of(w, id) else {
                    return ().into_lua_multi(lua);
                };
                if let Some(v) = &value {
                    let empty = std::collections::BTreeMap::new();
                    let map = w.script_state.get(&account).unwrap_or(&empty);
                    check_total(
                        map,
                        &key,
                        v,
                        limits.per_character,
                        "sm.saved",
                        "this character",
                        "character_kb",
                    )?;
                }
                // a pack writing a key it never read still takes the bare one's place
                let take = key.takes_over(w, account);
                if key.pack.is_none() {
                    w.script_saved_loose.insert((account, key.bare.clone()));
                }
                put_saved(w, account, &key.stored, value);
                if take {
                    put_saved(w, account, &key.bare, None);
                }
                ().into_lua_multi(lua)
            }
            "saved_world_get" => {
                let key = SavedKey::from(lua, &args, 0, 2, op, "sm.saved_world")?;
                match w.script_world_state.get(&key.stored) {
                    Some(text) => silvermere_script::saved::decode(lua, text)?.into_lua_multi(lua),
                    None => ().into_lua_multi(lua),
                }
            }
            "saved_world_keys" => {
                let scope = saved_scope(lua, &args, 0, op)?;
                let keys: Vec<String> = w
                    .script_world_state
                    .keys()
                    .filter_map(|k| scoped_key(&scope, k))
                    .collect();
                keys.into_lua_multi(lua)
            }
            "saved_world_set" => {
                let key = SavedKey::from(lua, &args, 0, 2, op, "sm.saved_world")?;
                if !key.own {
                    return Err(silvermere_script::mlua::Error::runtime(format!(
                        "sm.saved_world: pack `{}`'s values can only be read by other scripts",
                        key.pack.as_deref().unwrap_or("")
                    )));
                }
                let raw = args.get(1).cloned().unwrap_or(Value::Nil);
                let limits = w.script_store_limits;
                let value = silvermere_script::saved::encode(&raw, limits.value).map_err(|e| {
                    silvermere_script::mlua::Error::runtime(format!(
                        "sm.saved_world: {}: {e}",
                        key.bare
                    ))
                })?;
                if let Some(v) = &value {
                    check_total(
                        &w.script_world_state,
                        &key,
                        v,
                        limits.per_world,
                        "sm.saved_world",
                        "the world",
                        "world_kb",
                    )?;
                }
                let changed = match &value {
                    Some(v) => {
                        w.script_world_state
                            .insert(key.stored.clone(), v.clone())
                            .as_ref()
                            != Some(v)
                    }
                    None => w.script_world_state.remove(&key.stored).is_some(),
                };
                if changed {
                    w.outbox.push(crate::event_loop::EngineOutput::Persist(
                        crate::event_loop::PersistRequest::ScriptWorldState {
                            key: key.stored,
                            value,
                        },
                    ));
                }
                ().into_lua_multi(lua)
            }
            _ => Err(silvermere_script::mlua::Error::runtime(format!(
                "no world operation `{op}`"
            ))),
        }
    }
}

/// An `sm.saved` key as the store keeps it: the pack's name before it (`armsman:tactic`), or
/// bare for a loose script (design/script-store.md).
struct SavedKey {
    /// The key as stored.
    stored: String,
    /// The key the script gave.
    bare: String,
    /// The pack whose value it is, if any.
    pack: Option<String>,
    /// Whether it's the calling script's own value (not another pack's, read by name).
    own: bool,
}

impl SavedKey {
    /// From an operation's arguments: the session, the key, the value (for a write), then
    /// the pack a script named with `sm.saved(p, pack)`, if any.
    fn new(lua: &Lua, args: &MultiValue, op: &str) -> silvermere_script::mlua::Result<SavedKey> {
        SavedKey::from(lua, args, 1, 3, op, "sm.saved")
    }

    /// The key from argument `key_at` and the named pack from argument `pack_at`; `what`
    /// names the call in errors.
    fn from(
        lua: &Lua,
        args: &MultiValue,
        key_at: usize,
        pack_at: usize,
        op: &str,
        what: &str,
    ) -> silvermere_script::mlua::Result<SavedKey> {
        let bare: String = arg(lua, args, key_at, op)?;
        if bare.is_empty() || bare.len() > 64 || bare.contains(':') {
            return Err(silvermere_script::mlua::Error::runtime(format!(
                "{what}: `{bare}`: a key is 1-64 characters, with no `:`"
            )));
        }
        let caller = silvermere_script::define::script_pack(lua);
        let named: Option<String> = arg(lua, args, pack_at, op)?;
        if let Some(p) = &named
            && !silvermere_script::pack::valid_pack_name(p)
        {
            return Err(silvermere_script::mlua::Error::runtime(format!(
                "{what}: `{p}` isn't a pack name"
            )));
        }
        let own = named.is_none() || named == caller;
        let pack = named.or(caller);
        Ok(SavedKey {
            stored: silvermere_script::ids::scoped(pack.as_deref(), &bare),
            bare,
            pack,
            own,
        })
    }

    /// Whether the calling pack takes over the bare key's value: it's the pack's own key,
    /// the bare key has a value, and no loose script has written it since the start.
    fn takes_over(&self, w: &World, account: silvermere_types::ids::AccountId) -> bool {
        self.own
            && self.pack.is_some()
            && w.script_state
                .get(&account)
                .is_some_and(|m| m.contains_key(&self.bare))
            && !w.script_saved_loose.contains(&(account, self.bare.clone()))
    }
}

/// Whose keys `s:keys()` lists: the pack named by `sm.saved(p, pack)` (argument `i`), else
/// the calling script's pack; `None` for a loose script's bare keys.
fn saved_scope(
    lua: &Lua,
    args: &MultiValue,
    i: usize,
    op: &str,
) -> silvermere_script::mlua::Result<Option<String>> {
    let named: Option<String> = arg(lua, args, i, op)?;
    match named {
        Some(p) if !silvermere_script::pack::valid_pack_name(&p) => Err(
            silvermere_script::mlua::Error::runtime(format!("sm.saved: `{p}` isn't a pack name")),
        ),
        Some(p) => Ok(Some(p)),
        None => Ok(silvermere_script::define::script_pack(lua)),
    }
}

/// The script's key for stored key `k` if it belongs to `scope` (a pack, or `None` for
/// loose scripts' bare keys).
fn scoped_key(scope: &Option<String>, k: &str) -> Option<String> {
    match (scope, k.split_once(':')) {
        (Some(p), Some((kp, rest))) if kp == p => Some(rest.to_string()),
        (None, None) => Some(k.to_string()),
        _ => None,
    }
}

/// Refuses setting `key` to `value` when the pack's values in `map` (a loose script's: the
/// bare keys) would then be more than `max` bytes, keys and values together. A write that
/// doesn't grow the total is let through, so values saved under a higher limit can still
/// shrink.
fn check_total(
    map: &std::collections::BTreeMap<String, String>,
    key: &SavedKey,
    value: &str,
    max: usize,
    what: &str,
    whose: &str,
    setting: &str,
) -> silvermere_script::mlua::Result<()> {
    let mut before = 0;
    let mut old = 0;
    for (k, v) in map {
        if scoped_key(&key.pack, k).is_none() {
            continue;
        }
        before += k.len() + v.len();
        if *k == key.stored {
            old = k.len() + v.len();
        }
    }
    let after = before - old + key.stored.len() + value.len();
    if after > max && after > before {
        let owner = match &key.pack {
            Some(p) => format!("pack `{p}`'s"),
            None => "loose scripts'".to_string(),
        };
        return Err(silvermere_script::mlua::Error::runtime(format!(
            "{what}: {}: {owner} values for {whose} would be {after} bytes, and the most is {} ([scripts.store] {setting})",
            key.bare,
            silvermere_script::saved::size_text(max)
        )));
    }
    Ok(())
}

/// Moves the bare key's value to the pack's key, and returns it.
fn take_over_saved(
    w: &mut World,
    account: silvermere_types::ids::AccountId,
    key: &SavedKey,
) -> Option<String> {
    let value = w.script_state.get(&account)?.get(&key.bare).cloned()?;
    put_saved(w, account, &key.stored, Some(value.clone()));
    put_saved(w, account, &key.bare, None);
    Some(value)
}

/// Sets (or with `None` removes) one saved value, and queues the database write if it
/// changed.
fn put_saved(
    w: &mut World,
    account: silvermere_types::ids::AccountId,
    key: &str,
    value: Option<String>,
) {
    let map = w.script_state.entry(account).or_default();
    let changed = match &value {
        Some(v) => map.insert(key.to_string(), v.clone()).as_ref() != Some(v),
        None => map.remove(key).is_some(),
    };
    if map.is_empty() {
        w.script_state.remove(&account);
    }
    if changed {
        w.outbox.push(crate::event_loop::EngineOutput::Persist(
            crate::event_loop::PersistRequest::ScriptState {
                account,
                key: key.to_string(),
                value,
            },
        ));
    }
}

/// A worn location by its name (`"OffHand"`, `"Torso"`, any case).
fn worn_location(name: &str) -> Option<silvermere_types::enums::WornLocation> {
    silvermere_types::enums::WornLocation::ALL
        .iter()
        .copied()
        .find(|l| format!("{l:?}").eq_ignore_ascii_case(name))
}

fn enum_name(v: impl std::fmt::Debug) -> String {
    format!("{v:?}")
}

/// One field of an item handle; nil for an item the world lacks or an unknown field.
fn item_field(w: &World, lua: &Lua, n: i64, key: &str) -> silvermere_script::mlua::Result<Value> {
    let Some(it) = i32::try_from(n)
        .ok()
        .and_then(|n| w.items.get(&silvermere_types::ids::ItemNo(n)))
    else {
        return Ok(Value::Nil);
    };
    let int = |v: i64| Ok(Value::Integer(v));
    match key {
        "name" => it.name.as_str().into_lua(lua),
        "type" => enum_name(it.item_type).into_lua(lua),
        "worn" => enum_name(it.worn).into_lua(lua),
        "weapon_type" => enum_name(it.wpntype).into_lua(lua),
        "armour_type" => enum_name(it.armtype).into_lua(lua),
        "mindmg" => int(i64::from(it.mindmg)),
        "maxdmg" => int(i64::from(it.maxdmg)),
        "speed" => int(i64::from(it.speed)),
        "accuracy" => int(i64::from(it.accuracy)),
        "ac" => int(i64::from(it.ac)),
        "dr" => int(i64::from(it.dr)),
        "strreq" => int(i64::from(it.strreq)),
        "weight" => int(i64::from(it.weight)),
        "limit" => int(i64::from(it.limit)),
        "cost" => int(i64::from(it.cost)),
        _ => Ok(Value::Nil),
    }
}

/// One field of a monster handle; nil for a monster no longer in the world.
fn monster_field(
    w: &World,
    lua: &Lua,
    n: i64,
    key: &str,
) -> silvermere_script::mlua::Result<Value> {
    let Some(m) = i32::try_from(n).ok().and_then(|n| {
        w.active_monsters
            .peek(silvermere_types::ids::ActiveMonsterId(n))
    }) else {
        return Ok(Value::Nil);
    };
    let int = |v: i64| Ok(Value::Integer(v));
    match key {
        "name" => m.name.as_str().into_lua(lua),
        // its kind's name, whatever name it's shown by
        "kind_name" => w
            .monsters
            .get(&m.knownnum)
            .map_or(m.name.as_str(), |k| k.name.as_str())
            .into_lua(lua),
        "number" => int(i64::from(m.knownnum.0)),
        "level" => int(i64::from(m.level)),
        "hp" => int(i64::from(m.hp)),
        "maxhp" => int(i64::from(m.maxhp)),
        // hit points it heals each slow tick (every 30 seconds)
        "hpregen" => int(i64::from(m.hpregen)),
        "ac" => int(i64::from(m.ac)),
        "dr" => int(i64::from(m.dr)),
        "map" => int(i64::from(m.map.0)),
        "room" => int(i64::from(m.room.0)),
        "pinned" => w.active_monsters.is_pinned(m.number).into_lua(lua),
        // the hours its kind waits to come back after a kill (0: no wait), for packs that
        // treat a boss apart
        "regenhrs" => int(w
            .monsters
            .get(&m.knownnum)
            .map_or(0, |k| i64::from(k.regenhrs))),
        // the kind's stock experience value, for packs that rank monsters
        "level_value" => int(w.monsters.get(&m.knownnum).map_or(0, |k| i64::from(k.exp))),
        // the level a player needs to charm its kind; 999 and above: never
        "charm_level" => int(w
            .monsters
            .get(&m.knownnum)
            .map_or(0, |k| i64::from(k.charmlvl))),
        "down" => m
            .flags
            .contains(silvermere_types::flags::ActiveMonsterFlags::DOWN)
            .into_lua(lua),
        _ => Ok(Value::Nil),
    }
}

/// One field of a spell handle; nil for a spell the world lacks.
fn spell_field(w: &World, lua: &Lua, n: i64, key: &str) -> silvermere_script::mlua::Result<Value> {
    let Some(s) = i16::try_from(n)
        .ok()
        .and_then(|n| w.spells.get(&silvermere_types::ids::SpellNo(n)))
    else {
        return Ok(Value::Nil);
    };
    let int = |v: i64| Ok(Value::Integer(v));
    match key {
        "name" => s.name.as_str().into_lua(lua),
        "short" => s.shortnm.as_str().into_lua(lua),
        "energy" => int(i64::from(s.energy)),
        "mana" => int(i64::from(s.mana)),
        "diff" => int(i64::from(s.diff)),
        "level" => int(i64::from(s.level)),
        "type" => enum_name(s.spell_type).into_lua(lua),
        "target" => enum_name(s.target).into_lua(lua),
        "element" => enum_name(s.element).into_lua(lua),
        // whether it does damage: what a blow-replacing cast must do
        "damages" => s
            .abilities
            .iter()
            .any(|&(a, _)| {
                matches!(
                    a,
                    silvermere_types::enums::Ability::DamageNoArmour
                        | silvermere_types::enums::Ability::DamageArmour
                        | silvermere_types::enums::Ability::StealHp
                )
            })
            .into_lua(lua),
        _ => Ok(Value::Nil),
    }
}

/// The account of the character on `id`.
fn account_of(w: &World, id: SessionId) -> Option<silvermere_types::ids::AccountId> {
    w.session(id).and_then(|s| s.account.as_ref()).map(|a| a.id)
}

/// One field of a player handle; nil for a player not in the game or an unknown field.
fn player_field(
    w: &World,
    lua: &Lua,
    id: SessionId,
    key: &str,
) -> silvermere_script::mlua::Result<Value> {
    let Some(p) = w.session(id).and_then(|s| s.player()) else {
        return Ok(Value::Nil);
    };
    let int = |n: i64| Ok(Value::Integer(n));
    match key {
        "name" => p.firstname.as_str().into_lua(lua),
        "full_name" => format!("{} {}", p.firstname, p.lastname)
            .trim()
            .into_lua(lua),
        "level" => int(i64::from(p.level)),
        "class" => int(i64::from(p.class.0)),
        "class_name" => w
            .classes
            .get(&p.class)
            .map(|c| c.name.clone())
            .into_lua(lua),
        "race" => int(i64::from(p.race.0)),
        "hp" => int(i64::from(p.hp)),
        "maxhp" => int(i64::from(p.maxhp)),
        "mana" => int(i64::from(p.mana)),
        "maxmana" => int(i64::from(p.maxmana)),
        "energy" => int(i64::from(p.energy)),
        "maxenergy" => int(i64::from(p.maxenergy)),
        "map" => int(i64::from(p.map.0)),
        "room" => int(i64::from(p.room.0)),
        "str" => int(i64::from(p.str)),
        "int" => int(i64::from(p.intel)),
        "wil" => int(i64::from(p.wil)),
        "agi" => int(i64::from(p.agi)),
        "hea" => int(i64::from(p.hea)),
        "cha" => int(i64::from(p.cha)),
        "evil" => int(i64::from(p.evil)),
        "spellcast" => int(i64::from(p.spellcast)),
        // the possessive pronoun combat lines use: his, her or its
        "his" => crate::combat::possessive_pronoun(Some(p)).into_lua(lua),
        // an operator: the sysop or a game operator, as the SYSOP command allows
        "sysop" => w
            .session(id)
            .is_some_and(|s| s.flags.sysop || s.flags.gameop)
            .into_lua(lua),
        // the monster the player's auto-combat is against, while it goes on: an ended fight
        // keeps its entry's target, a number a later monster may be given
        "target" => match w.autocombat.entry(id).target {
            Some(crate::combat::AutoTarget::Monster(m))
                if w.is_in_game(id) && crate::combat::is_inside_autocombat(w, id) =>
            {
                int(i64::from(m.0))
            }
            _ => Ok(Value::Nil),
        },
        "exp" => int(i64::from(p.exp)),
        "weapon" => int(i64::from(p.weapon.0)),
        _ => Ok(Value::Nil),
    }
}
