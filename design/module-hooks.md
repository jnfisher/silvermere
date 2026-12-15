# Module hooks and the debug meta-module (note, 2026-12-14)

Not designed yet: Jeff's requirements, to plan alongside the monsters work.

## Module hooks

Hooks that one pack defines and other packs subscribe to, the way packs subscribe to the engine's hooks today.

- A pack declares and fires its own events, e.g. `sm.emit('war:front_moved', front)`; others subscribe with
  `sm.on('war:front_moved', fn)`. Names are pack-scoped (`pack:event`) so packs can't collide.
- Same rules as engine hooks: registration order, budgets, a hook's error is logged and doesn't stop the others.
- Returns: an event's declaration says whether answers are ignored, first-non-nil, or tables edited in place.
- Discovery: a pack can list the events another pack declares (needed by the debugger below).
- Fits the planned library packs (`sm.require`, design/pets.md) and pack `depends` in pack.toml.

## The debug meta-module (a pack in silvermere-modules)

Goal: when something odd happens in game, turn on debug output for the packs involved, watch it in the client, and
capture it (client logging).

- **Opt in:** a pack becomes "debug enabled" by registering with the debugger: its name, its feeds (e.g.
  `spawns`, `traits`, `ai`) and levels (`error`, `info`, `trace`). It writes with something like
  `debug.log('spawns', 'trace', fmt, ...)`, which costs nothing when nobody is subscribed.
- **Per character:** each character has its own subscriptions, so several characters online at once can each watch
  different feeds, or the same feed from different rooms. Subscriptions are kept with `sm.saved(p)` across logins.
- **In-game commands** (sysop or a debug flag only):
  - `debug list`: the debug-enabled packs, their feeds and levels;
  - `debug on <pack>[.<feed>] [level]` and `debug off <pack>[.<feed>]|all`;
  - `debug show`: what this character is subscribed to.
- **Output:** a tagged line to the subscribed character (`[dbg spawns trace] ...`), in a colour of its own so a client
  trigger can split it into a capture window or log file.
- **Filters, later:** only events in my room, about a given monster or player.

## Engine pieces this needs

1. Pack-defined events: declare, emit, subscribe, list (module hooks above).
2. A cheap "is anyone listening" check, so packs don't build debug strings for nobody.
3. Possibly engine-side feeds as well: the engine's own hooks (spawns, monster AI, combat rolls) publishing to the
   debugger, so stock behaviour can be traced too.
