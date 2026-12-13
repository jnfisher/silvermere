# commons: a Lua library pack, roll hooks and a script RNG

Status: **agreed** (2026-12-13), with Jeff's answers in [Decisions](#decisions); being built: steps 2
(the `silvermere_rng_guard` crate, `sm.rng_guard` and the RNG_guard pack) 3 (roll hooks)
and 4 (the commons skeleton) are in, and of step 5, lucky crits and sure blows (commons.combat;
`crit_rolls`, `flat_hit` and `extra_blow`'s `hit_chance` gone from the engine) and the walks
(commons.walk: `'random'`, `on_done`, the hand-over from a blow and `way_back`; the engine keeps
`m:walk` over a list of directions, `p:walk`, and `sm.after_blow` in place of the walk queue), and the power list (commons.powers over the
read-only `p:book()`, in place of `p:show_powers`). Step 5 is done. The library pack is
**commons** (in silvermere-modules, folder `commons`). The script RNG is the crate
`silvermere_rng_guard`, switched on by the **RNG_guard** mod pack.

- [Summary](#summary)
- [The rule](#the-rule)
- [What moves to the library](#what-moves-to-the-library)
- [Roll hooks](#roll-hooks)
- [The script RNG](#the-script-rng)
- [Order of work](#order-of-work)
- [Decisions](#decisions)
- [Questions](#questions)

## Summary

- The friendly API the Kensei and Sohei need (walks, heals, power lists, lucky crits, sure
  blows) moves out of the engine into a **Lua library pack** in silvermere-modules. Class packs
  `depends` on it.
- The engine keeps only **seams**, which are inert until a script uses them:
  - **hooks**: the engine calls Lua, and with nothing hooked it does what stock does;
  - **primitives**: Lua calls the engine, and with no script calling them nothing changes.
- **Roll hooks** let a script change a blow's rolls as they're made: the hit, the crit, the
  damage and the dodge. With no hook, a blow draws exactly the stock numbers in the stock order.
- **The script RNG** is an optional crate that gives Lua a random stream of its own, seeded
  apart from the server's. With it on, a script's draws don't move the server's stream. With it
  off (the default), scripts draw from the server's stream as they do today.

## The rule

Jeff's rule (2026-12-13): **behaviour lives in Lua; the engine only adds ways for Lua to reach
it, and each does nothing when no script uses it.** Stock code paths stay as they are, so no
change can alter the game by accident.

**The aim is that every engine mechanic and operation can be hooked or reached** (Jeff,
2026-12-13). That may not be possible everywhere, but seams that stand between the scripts and
the plan's later work come first: events, and roaming monsters that fight other monsters.
Primitives count: a call that sits unused until a script makes it is as inert as a hook.

Two tests for any engine change:

1. **With no scripts loaded, does every stock path run the same code and draw the same random
   numbers in the same order?** It must.
2. **Is it game logic, or a way in?** "A crit rolls damage up to 5 times and keeps the best" is
   game logic, so it belongs in Lua. "A script may replace the damage roll" is a way in.

## What moves to the library

What's on the stacked `engine/*` branches today, and where each piece ends up:

| Piece | Today | After |
|---|---|---|
| `learns_power` hook | engine hook | stays: a hook |
| `round_order` hook | engine hook | stays: a hook |
| `crit_rolls` on the fighter | rules-crate logic | **goes**: a `damage_roll` hook in the library re-rolls a crit with `math.random` |
| `flat_hit` on the fighter | rules-crate logic | **goes**: `hit_roll` and `dodge_roll` hooks set the chance and cancel the dodge |
| `extra_blow` `hit_chance`, `dealt_pct`, `critical` | engine options | `critical` and `dealt_pct` stay (see [Decisions](#decisions)); `hit_chance` goes: roll hooks fire on extra blows too |
| `p:show_powers` | engine call over the stock display | a read-only primitive for the book's slots; the list's formatting moves to Lua |
| `p:heal` | engine call | stays as a primitive (Lua can't write HP any other way) |
| `m.regenhrs` | engine read | stays: a read-only primitive |
| `sm.room.exits` | engine read | stays: a read-only primitive |
| `sm.room.way_back` | Lua in the engine's prelude | moves to the library as is |
| `sm.room.tell` | engine call | stays: a primitive (lines to a room the script isn't in) |
| `m:walk` | engine call over the stock move, with refusal reasons | the primitive stays (it has to reuse the stock rules); `'random'` and the options move to Lua |
| `p:walk` | engine call over the stock move | the primitive stays; any options move to Lua |
| queued walks and `on_done` | Lua in the prelude, plus an engine drain | the queue moves to the library; the engine keeps a generic "after the attack" hook to drain it |

`m:walk`'s `'random'` shuffles with the server's RNG today. In the library it uses
`math.random`, so it follows the script RNG setting.

## Roll hooks

`silvermere-rules` has no Lua, so the seam is a trait passed into `resolve`:

```rust
pub trait Rolls {
    fn hit(&mut self, roll: &mut i32, chance: &mut i32) {}
    fn crit(&mut self, critical: &mut bool) {}
    fn damage(&mut self, damage: &mut i32, min: i32, max: i32, critical: bool) {}
    fn dodge(&mut self, dodged: &mut bool) {}
}
pub struct Stock;          // every method empty
impl Rolls for Stock {}
```

- `resolve(atk, def, mv, rng)` becomes `resolve_with(atk, def, mv, rng, &mut Stock)`. That's
  the same code with the same draws, and the empty methods compile away.
- The engine passes its own `Rolls`, which fires `hit_roll`, `crit_roll`, `damage_roll` and
  `dodge_roll` at the Blow tier, only when a script hooked that roll (`has_hooks`).
- **Each hook runs after the stock draw.** The hook may change the result, but the stock
  number has already been drawn. Hooks that change nothing leave the blow's draws exactly
  the stock game's. A hook that changes a result changes what follows in the blow as the
  game would have it (a miss made a hit goes on to roll the crit, damage and dodge, which a
  miss wouldn't draw), and the script's own `math.random` calls are extra: with RNG_guard
  on, those come from the scripts' stream.
- **A blow that isn't made** (a round ends on one the attacker's energy can't pay for, rolled
  and then dropped) is offered to nobody.
- **Extra blows too:** `r.extra` is `true` for a script's extra blow.

Each hook gets the attacker and defender handles and a table:

| Hook | Reads | May set |
|---|---|---|
| `hit_roll` | `roll`, `chance`, `move` | `chance`, or `hit = true / false` |
| `crit_roll` | `critical`, `chance` | `critical` |
| `damage_roll` | `damage`, `min`, `max`, `critical` | `damage` |
| `dodge_roll` | `dodged`, `chance` | `dodged` |

Lucky crits in the library, as a sketch:

```lua
sm.on('damage_roll', function(a, d, r)
  local n = lib.crit_rolls(a)               -- the library's own record of who has it
  if not r.critical or n <= 1 then return end
  for _ = 2, n do r.damage = math.max(r.damage, math.random(r.min, r.max)) end
end)
```

The off-guard roll (a negative dodge) stays stock and gets no hook for now: no class wants it.

## The script RNG

**The default leeches.** Scripts' `math.random` draws from the server's stream, as it does
today. A combat run twice from the same seed, once with such a mod and once without, comes out
differently: the mod's draws take numbers the stock game would have used.

**The optional crate, `silvermere_rng_guard`** (`crates/silvermere_rng_guard`), gives scripts a
stream of their own. **The RNG_guard mod pack switches it on**:

- **The same generator:** a `SeededRng` (ChaCha8 under Borland's `rand()`), so `math.random`
  gives values of the same shape.
- **Seeded apart:** from the OS (`getrandom`) when the guard goes on, never from the server's
  stream, so turning it on draws nothing from the server's stream.
- **Built in by a cargo feature**, `rng_guard`: the crate is an `optional = true` dependency of
  the engine, which `bin/silvermere` passes through. Proposed: on by default, so a sysop's only
  switch is the pack.
- **Switched on by the pack:** RNG_guard (in silvermere-modules) calls a Load-tier primitive,
  `sm.rng_guard{ seed = n }` (or `sm.rng_guard()` for a seed from the OS), when it loads. The
  call only records the ask; the engine switches the guard on once every script has loaded. Installing the pack turns the guard on, and removing
  it (`silvermere scripts remove`) turns it off. No engine config key. On a server built without
  the feature, the call fails with a clear error naming the feature, and the pack says so on
  load.
- **Seeded by hand for tests:** the pack's `[settings] seed = 1234` in its `pack.toml`, passed to
  the call (as `game.rng_seed` seeds the server's stream). Engine tests call
  `lua::rng_guard(world, Some(Some(1234)))` directly.
- **Without the pack**, `math.random` and the primitives draw from the server's stream, as today.

The swap point already exists: `math.random` draws from `Host::rng()`, which the engine
answers with `&mut world.rng`. With the crate on, it answers with the script stream instead.

**What a script causes** is more than its own `math.random`. Primitives can draw too:
`extra_blow` rolls a whole blow, `m:walk` rolls the slowed check, and `p:walk` rolls a sneak.
With the crate on, the engine swaps the script stream into `world.rng` while a primitive runs,
so everything a script causes draws from the script's stream and every stock event draws from
the server's. That's the twin-run promise: the same server seed and the same players' inputs
give the same stock draws, mod or no mod. The game itself can still differ (a monster a
script killed doesn't attack any more), but no numbers get stolen.

## Order of work

1. This design, agreed.
2. The script RNG crate and its switch: tests show a script's draws leave the server stream
   untouched with it on, and take numbers from it with it off.
3. Roll hooks (the `Rolls` seam and the four hooks). Tests: with no hooks, a seeded fight draws
   the same numbers as before, roll for roll; each hook can set its result.
4. The commons pack skeleton in silvermere-modules: `pack.toml`, `sm.require`, its docs page.
5. Move the pieces in [the table](#what-moves-to-the-library), one PR each: lucky crits and
   sure blows onto roll hooks (dropping `crit_rolls` and `flat_hit` from the rules crate),
   then show_powers, the walks' options and queue, and way_back.
6. Rebase the Kensei and Sohei designs on the library.

## Decisions

Jeff, 2026-12-13:

1. **The library pack is commons**: `depends = ["commons"]` in a class pack's `pack.toml`,
   `local commons = sm.require('commons')` in its scripts.
2. **The script RNG is the crate `silvermere_rng_guard`, switched on by the RNG_guard mod pack**
   (the `rng_guard` feature builds the crate in; the pack turns it on).
3. **Primitives meet the rule.** The aim is that everything can be hooked or reached, with the
   seams for events and monster-on-monster fights first ([The rule](#the-rule)).
4. **Its own crate**, as cargo's optional dependencies make that easy.
5. **Primitives draw from the script stream too**, when RNG_guard is on. It's invisible: a mod
   author can't tell which stream they're drawing from.
6. **`dealt_pct`: whatever gives the most control.** It stays as an `extra_blow` option, applied
   after the rolls and before the hit-point cap: a share has to be taken there, and the `blow`
   hook doesn't fire on extra blows. On top of that, the **roll hooks fire on extra blows**,
   with `r.extra = true`, so the library's lucky crits and sure blows work on a script's blows
   as on the round's. A hook that shouldn't touch extra blows checks `r.extra`.
7. **The server's own seed** was already there: `game.rng_seed` (`serve --seed N`). A twin run is
   two servers on the same seed, one with the mod and one without; the RNG_guard pack's `seed`
   setting fixes the script stream the same way.

## Questions

None open.
