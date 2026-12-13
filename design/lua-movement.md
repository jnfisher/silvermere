# Moving players and monsters from Lua

Status: **proposed** (2026-12-12), and being built (2026-12-13): steps 1 to 5 and 7 of the [order of work](#order-of-work) are in (2026-12-13); forced player moves (6) wait for a class that needs them. `p:walk` has no `sneak` or `quiet` yet: a sneaking player's walk is a sneak, as a typed one's is. One movement API for scripts,
shared by everything that needs it: events (patrols, escorts, a current that sweeps players
away, a monster that chases or flees), scripted monsters, and class abilities in
silvermere-modules (the Kensei's Striking and Dancing Mongoose Jutsu, the Sohei's Way of the
Typhoon). Built on the room hooks of [rooms.md](rooms.md).

Since built, split by [script-library.md](script-library.md): the engine keeps the primitives
(`m:walk` over a direction or a list, `p:walk`, `sm.room.exits`, `sm.room.tell`, and a generic
`sm.after_blow` in place of the walk queue), and `'random'`, `on_done`, the hand-over from a
blow's hooks and `way_back` are the commons pack's `commons.walk`. The API below is the one a
pack sees through commons.

- [Summary](#summary)
- [What's there today](#whats-there-today)
- [The calls](#the-calls)
- [Walks and forced moves](#walks-and-forced-moves)
- [The answer](#the-answer)
- [Lines](#lines)
- [Hooks and tiers](#hooks-and-tiers)
- [Examples](#examples)
- [Order of work](#order-of-work)
- [Questions](#questions)

## Summary

- **`sm.room.exits(map, room)`** reads a room's exits as they are now: where each leads, its
  kind, and whether it's open.
- **`p:walk(dir, opts)`** and **`m:walk(dir, opts)`** move a player or a monster through an exit,
  by the **same path** the engine uses for its own walks, so every rule, room hook and party
  rule holds. `dir = 'random'` tries the usable exits in random order.
- **`forced = true`** makes it a **push**: the mover's own will doesn't count (held, slowed,
  knocked down, too heavy a load, a group to wait for), but the exit and the room still do.
- **`sm.room.tell(map, room, text)`** sends a line to a room the script isn't standing in.
- **From a blow's hooks** a move is queued and made when the blow is over, as
  `Player:counter` is today.

## What's there today

Most of the machinery exists; this puts a door on it.

| Piece | Where | What it does |
|---|---|---|
| a player's walk | `cmd_move` (commands/movement.rs), `move_user_with` | exits, doors, encumbrance, sneaking, the room hooks; **a party member who walks off leaves the party**, and a leader's followers step after it (`followers_move`) |
| a monster's walk | `move_monster` (monsters/move_monster.rs) | held and slowed monsters, knock-downs, groups waiting for a leader, stationary monsters, rooms of another area (with the Angel, Quest and Guard rules), locked doors and gates, traps, special exits, a full room; a leader takes its group along |
| a random usable exit | `pick_valid_random_direction` | one random walkable exit (the stock Flee effect uses it with `move_monster`) |
| a teleport | `sm.room.move(map, room, p)` | puts a player in a room, ignoring exits; runs `before_enter` forced |
| room hooks | lua/rooms.rs | `before_enter`, `after_enter`, `before_exit`, `after_exit`, `tick`, for players and monsters |
| a queued blow | `Player:counter` / `run_counters` | an action a Blow-tier hook asks for, made once the blow is over |
| lines | `p:tell`, `p:say_room` | the player, and the player's own room |

What's missing: **no Lua call moves a player or a monster through an exit**, Lua can't read a
room's exits, and it can't send a line to another room.

## The calls

```lua
-- exits, as they are now
local ex = sm.room.exits(map, room)
-- ex.east = { map = 1, room = 356, kind = 'door', open = true, locked = false, hidden = false }
-- a direction with no exit is absent

-- the direction in `to` that leads back to `from`, or nil (exits needn't be two-way)
local back = sm.room.way_back(from, to)          -- prelude Lua, over sm.room.exits

-- walks
local ok, why = p:walk('east')                   -- a player's walk
local ok, why = p:walk('east', { sneak = true }) -- a sneak, as SNEAK EAST
local ok, why = m:walk('north')                  -- a monster's own walk
local ok, why = m:walk('random')                 -- any usable exit, tried in random order

-- forced moves (pushes)
local ok, why = m:walk('random', { forced = true, quiet = true })
local ok, why = p:walk('north', { forced = true })

-- a line to a room
sm.room.tell(map, room, 'An orc comes flying in from the south!', 'red', { except = p })
```

`dir` is a direction name (`'north'` ... `'down'`, with the short forms `n`, `ne`, `u` and so on)
or `'random'`. With `'random'` the answer says which way it went.

Options, all off by default:

| Option | Players | Monsters | Meaning |
|---|---|---|---|
| `forced` | yes | yes | a push ([below](#walks-and-forced-moves)) |
| `quiet` | yes | yes | leave out the stock walk-out and walk-in lines, so the script prints its own |
| `sneak` | yes | no | a sneak, as `SNEAK <dir>` (not with `forced`) |
| `followers` | yes | yes | `false` keeps a leader's party or group from stepping after it. Default: the stock rule (they follow a walk, not a push) |

## Walks and forced moves

What each kind of move checks. **Walk** is exactly the engine's own walk; **forced** keeps what
belongs to the exit and the room, and drops what belongs to the mover.

| Rule | Player walk | Player forced | Monster walk | Monster forced |
|---|---|---|---|---|
| there's an exit that way | yes | yes | yes | yes |
| locked door, gate or key exit | refuses | refuses | refuses (Guard and Quest monsters pass, as stock) | refuses (as the walk) |
| special exits (map change, spell, toll, item, hidden, remote) | stock rules | refuses | refuses | refuses |
| a trapped exit | springs | springs | springs | springs |
| the far room is full, or another area's (monsters) | stock | stock | refuses | refuses |
| `before_exit` / `before_enter` room hooks | can refuse | run with `ctx.forced`, can't refuse | can refuse | run with `ctx.forced`, can't refuse |
| held, paralysed | refuses | **ignored** | refuses (Hold) | **ignored** |
| slowed | stock | **ignored** | stays half the time | **ignored** |
| knocked down | stock | **ignored** | getting up takes the move | **ignored**, and stays down |
| too heavy a load | refuses | **ignored** | - | - |
| waiting for a group leader | - | - | stays | **ignored** |
| stationary monsters | - | - | never move | **still refused** |
| a party member walking off | leaves the party | stays in the party (it didn't choose to go) | - | - |
| a leader's party or group | follows | doesn't follow | follows | doesn't follow |
| a player's combat target left behind | stock: combat ends | combat ends | the players fighting it lose their target, as stock | same |

The room hooks see `ctx.how = 'walk'` for a walk and `'push'` for a forced move (a new value
beside `'walk'`, `'teleport'`, `'follow'` and the rest), and `ctx.dir`, so a room can treat a
push differently.

`dir = 'random'` shuffles the room's exits and tries each in turn until one works, where
stock Flee tries a single random exit and stays if it fails.

## The answer

`ok` is `true` when the mover went. Then `why` is the direction it went (useful with
`'random'`). Otherwise `ok` is `false` and `why` says why, so a script can tell the player:

| `why` | Meaning |
|---|---|
| `'no_exit'` | no exit that way (or, with `'random'`, none usable) |
| `'closed'`, `'locked'` | a door or gate in the way |
| `'special'` | an exit this kind of move can't take |
| `'refused'` | a room hook said no, or the far room is another area's (monsters) |
| `'full'` | the far room has no room for a monster |
| `'held'`, `'slowed'`, `'down'`, `'waiting'`, `'heavy'` | the mover couldn't go (walks only) |
| `'stationary'` | a stationary monster |
| `'gone'` | the player or monster isn't there any more |

A player's walk refused for its own reasons (a locked door, too heavy a load) has already
told the player the stock line; a script adds its own only when it wants to.

## Lines

- **Stock lines** come with every move unless `quiet = true`: the walk-out line in the room
  left, the walk-in line in the room entered, the noise next door, and the new room shown to a
  player who moved.
- **`sm.room.tell(map, room, text, colour, opts)`** sends a line to everyone in a room, with
  `except = p` (one player) or `except = { p, q }` left out. It's the one way to reach a room the
  script's player isn't in: the arrival line of a push, an event's "you hear the gates close to
  the north".

## Hooks and tiers

- **`p:walk`, `m:walk` and `sm.room.tell`** are Action-tier calls, like `extra_blow` and
  `sm.room.move`: fine in commands, casts, room hooks, ticks and events.
- **From a Blow-tier hook** (`fighter`, `blow`, `monster_choice`), where only light calls are
  allowed, a walk is **queued**: `m:walk(...)` answers `nil` at once and the move is made when
  the blow is over, as `Player:counter` is (`run_counters`). An `on_done = function(ok, why)`
  option gets the answer. That's what the Sohei's Way of the Typhoon needs: it throws the foe
  out of the room from the `blow` hook of the hit that lands.
- **Depth:** a move sets off room hooks, which may move something else. The room hooks'
  depth limit (8) covers it, so two scripts pushing each other can't hang the game.

## Examples

**A patrol** (an event: a guard walks a beat):

```lua
local BEAT = { 'north', 'north', 'east', 'south', 'south', 'west' }
sm.room.on('tick', { map = 1, rooms = { 210 } }, function(ctx)
  for _, m in ipairs(sm.room.monsters(1, 210)) do
    if m.name == 'night watchman' then
      local s = sm.saved_world('patrols')
      local step = (s.step or 0) % #BEAT + 1
      if m:walk(BEAT[step]) then s.step = step end
    end
  end
end)
```

**A current** (an event: the river sweeps a player downstream):

```lua
sm.room.on('after_enter', { map = RIVER, room_type = 'Water', who = 'player' }, function(ctx)
  local p = sm.player(ctx.who.id)
  p:tell('The current drags you downstream!', 'cyan')
  p:walk('south', { forced = true })
end)
```

**A pull** (the Kensei's Striking Mongoose Jutsu, short):

```lua
local ok = p:walk(dir)                       -- party rules come with it
if not ok then return end
p:extra_blow{ target = foe, crit_add = 15 }
foe:anger(p)
local back = sm.room.way_back(start, here)
if back then p:walk(back) else p:tell('The way back is shut!') end
```

**A throw** (the Sohei's Way of the Typhoon, from the `blow` hook):

```lua
foe:walk('random', { forced = true, quiet = true, on_done = function(ok, dir)
  if ok then
    p:tell('You swing like a typhoon, hurling the ' .. foe.name .. ' out to the ' .. dir .. '!')
    local to = sm.room.exits(p.map, p.room)[dir]
    sm.room.tell(to.map, to.room, 'A ' .. foe.name .. ' comes flying in and crashes to the ground!')
    foe:knock_down(1)
  else
    p:tell('The ' .. foe.name .. ' slams into the wall and crumples to the ground!')
    foe:knock_down(2)
  end
end })
```

## Order of work

Small stacked PRs, each tested on the fixture worlds:

1. **`sm.room.exits`** and **`sm.room.way_back`**: read-only, no risk. Tests: every exit kind,
   a closed and a locked door, a one-way exit.
2. **`sm.room.tell`**, with `except`.
3. **`m:walk`**, the plain walk: a door on `move_monster`, with the answer and `quiet`. Tests:
   each refusal in the table; a leader's group follows.
4. **Forced monster moves**: a `forced` flag through `move_monster`'s checks (the "before the
   exit" half skipped, the exit and room half kept), `'random'` trying every exit, no
   followers, `ctx.how = 'push'`. Tests: a held, slowed and knocked-down monster is pushed; a
   stationary one isn't; a locked door, a full room and another area's room refuse it.
5. **`p:walk`**: the same path as `cmd_move`, with `sneak` and `quiet`. Tests: a member walking
   off leaves the party; a leader's party follows; a locked door and a heavy load refuse it;
   the room hooks run as for a typed walk.
6. **Forced player moves**: a push that ignores held and load, keeps the party, and can't be
   refused by the room hooks.
7. **Queued moves** from Blow-tier hooks, with `on_done`.
8. **Docs:** the mdBook reference page, and a tutorial (the patrol and the current).

Steps 1-4 and 7 are enough for the Sohei's Typhoon; steps 1, 2 and 5 for the Kensei's
Mongoose jutsu.

## Questions

1. **Forced moves of stationary monsters.** A push refuses them, so a class ability can't drag
   a shopkeeper or a boss out of its room. An event may want to move one anyway (a boss that
   retreats to an inner room). An `ignore_stationary` option for events, or let events
   despawn and spawn instead?
2. **Forced player moves and PvP.** Nothing in this design lets one player push another; a
   player ability that does would need the PvP rules (the level range and evil points). Leave
   it out until a class wants it?
3. **Pathfinding.** A monster walking to a room more than one step away (an escort, a chase)
   needs a route. Scripts can walk a fixed route today with this API; a `m:walk_toward(map,
   room)` that takes one step along the shortest path is the obvious next piece. Later?
