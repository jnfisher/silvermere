# Implementation plan: module hooks, the debugger, markers (2026-12-14)

Builds on design/module-hooks.md. Three repos: silvermere-lua (engine), silvermere-modules (packs),
Blightmud scripts (client, `.run/config` for the debug build). Each step is one small PR, tested.

## Phase 1: engine (silvermere-lua)

| # | PR | What |
|---|---|---|
| E1 | `hooks/pack-events` | `sm.event{ name, returns = 'none' \| 'first' \| 'edit' }` declares a pack event (scoped `pack:name`); `sm.emit(name, ...)` fires it; `sm.on('pack:name', fn)` subscribes; budgets and error isolation as engine hooks. Tests: two packs, order, an erroring subscriber |
| E2 | `hooks/pack-events-list` | `sm.events(pack)` lists declared events (for discovery); `sm.listening(name)` is a cheap "anyone subscribed?" check |
| E3 | `scripts/debug-sink` | `sm.debug_write(file, line)`: appends to a file under the server's `logs/debug/` (the sandbox has no `io`). Name checked (no paths), size cap and rotation from `[scripts.debug]` config. Off unless the sysop turns it on |
| E4 | `scripts/tell-tagged` | `p:tell(text, { tag = 'dbg' })`: a line sent with a fixed prefix and colour code that a client can match exactly, so the client can gag it. Also used for markers |

## Phase 2: the debugger pack (silvermere-modules, folder `debug/`)

| # | PR | What |
|---|---|---|
| D1 | `debug/01-core` | `debug.register(pack, { feeds = {...} })`, `debug.log(pack, feed, level, fmt, ...)` (returns at once when nobody listens). Levels `error < info < trace`. Built on E1/E2 |
| D2 | `debug/02-subscriptions` | Per-character subscriptions in `sm.saved(p)`: `debug on <pack>[.<feed>] [level]`, `debug off <pack>[.<feed>]\|all`, `debug show`, `debug list` (discovers registered packs and feeds). Sysop or a debug flag |
| D3 | `debug/03-output-modes` | Per character: `debug mode screen` (tagged lines, E4) or `debug mode file [name]` (server file, E3; file named per character or per session). Both can be on |
| D4 | `debug/04-markers` | `mark [text]`: a numbered marker line, `[dbg MARK 0042 2026-12-14T21:03:11Z char] text`, sent only to the character (not public) and written to the character's debug file. Every marker is kept (number, time, character, room, text). `mark note <n> <text>` adds notes later. `mark list`. `mark export` writes `<logname>.markers` next to the server log (number, time, room, text, notes) |
| D5 | `debug/05-engine-feeds` | Optional feeds from engine hooks the debugger can watch without the pack's help: `engine.spawn` (once spawn hooks exist), `engine.ai` (`monster_choice`), `engine.combat` (`fighter`/`blow` numbers) |
| D6 | `debug/06-docs` | Its own task, written only after D1-D4 are built and the debugger is verified working in game. Detailed docs: enabling the debugger (sysop config, the debug flag, `[scripts.debug]` and the server-side file output), making a pack debug-enabled (registering feeds, `debug.log`, levels, the listening check), the commands and output modes, markers and the marker file. A book chapter in silvermere-modules and the engine side in `docs/scripting.md` |

## Phase 3: War Mage debug feeds

The first class feeds: small in scope, so it tests the feed layout. One PR, registering with the debugger and logging
at its decision points. No behaviour changes.

### War Mage (`war-mage/war_mage.lua`)

| Feed | Where | info | trace |
|---|---|---|---|
| `spellstrike` | `cast`, `fighter` | Spellstrike triggered / refused | the cast table and the blow numbers it changes |
| `gear` | `can_use` | gear refused (why) | every check |
| `round` | `round_tick` | — | per-round state |

## Phase 4: Blightmud (client scripts)

Blocked by phase 3: nothing here starts until the War Mage feeds are merged and working, so the debugger's output,
discovery and markers have been proven by a real pack and the client side isn't redone.

| # | What |
|---|---|
| B1 | A trigger on the tagged prefix: gag the line on screen but keep it in the capture/log (or send it to a separate debug log). A toggle to show it on screen |
| B2 | Markers: on a `[dbg MARK nnnn ...]` line, add a row to a parallel `<capture>.markers` file, so a live capture without server access still has its marker index. A client-side `/note <n> <text>` writes notes to that file |

## Phase 5: Armsman debug feeds

More moving parts than the War Mage; well tested to about level 15. One PR (or one per feed if it grows). No behaviour
changes.

### Armsman (`armsman/armsman.lua`)

| Feed | Where | info | trace |
|---|---|---|---|
| `tactic` | TACTIC command, `equip_changed` shield check, `locked` | tactic changed / refused (why), forced back to Balanced | the 5-round lock, shield rule checks |
| `maneuver` | `maneuver()`, `take_charge`, `tick` | maneuver used / refused (cooldown left, no foe), charge regained | charge slots and cooldowns each round |
| `combat` | `fighter` (`own_blow`, `against`), `blow`, `swing`, `counter` | counters made | a/d numbers before and after the tactic's mods, blow damage changes |
| `threat` | `monster_choice` / `M.threatened` | — | per monster: players in room, share, odds added |
| `throw` | `best_throw`, `named_throw` | weapon chosen | candidates compared |

### Later classes

Warden (tame odds, pet rest healing), the warlock enchants (on-hit rows), Invisibility/Mercy (`monster_choice` draw):
same pattern, after the two above prove the feed layout.

## Phase 6: monster definitions (core data only)

After the Armsman feeds. Goal: build a monster like an orc thief from scratch in a pack, and nothing more. Monster
spells, grouping hooks, spawn hooks, traits, stealth and the rest of design/monsters-survey.md's gaps come after, one
at a time, each tried out on the old trade road.

| # | PR | What |
|---|---|---|
| M1 | `scripts/define-monster` | `sm.define.monster{ id = 'orc_thief', ... }` makes a new kind, numbered from the lock (like spells from 2000) and named with `sm.id.monster('orc_thief')`. Fields: `name`, `desc` (4 lines), `gender`, `alignment`, `level`, `exp`, `maxhp`, `hpregen`, `energy`, `ac`, `dr`, `magicres`, `bsdefense`, `followpct`, `charmlvl`, `charmres`, `undead`, `maxalive`, `regenhrs`, `montype`, `genindex`, `weapon`, `wornitem`, `abilities`. Checks ranges and that numbers it names (items, messages) exist |
| M2 | `scripts/define-monster-attacks` | `attacks = { { kind = 'normal', pct, accuracy, min, max, energy, hit/def/miss messages } ... }`, up to 5, Normal only for now (Spell and Rob refused with a clear error until monster spells are on the plan). `hitspell` left out |
| M3 | `scripts/define-monster-drops` | `items = { { item, uses, pct } ... }` (up to 10) and `cash` |
| M4 | `scripts/define-monster-text` | `arrivemsg`, `deathmsg`, `talktext`, `namelist`, using pack-defined messages and text blocks |
| M5 | tests + docs | An orc thief built from scratch (a pack monster, apart from the stock orc rogue; it becomes the stealth and backstab demo later) in a test pack: spawned with `sm.room.spawn{ monster = sm.id.monster('orc_thief') }`, fights, dies, drops, gives experience. Docs in `docs/scripting.md` and a book tutorial; the old trade road gets one pack-defined monster |

Left out on purpose: `spells`, `createspell`, `deathspell`, `hitspell`, `group`/`grouprole`/`maxfollow`, and
`{ change = n }` on stock kinds (planned separately).

## Phase 7: pack files (text-file storage for packs)

After M5. Scripts have no `io`; this gives each pack a file area of its own without SQL (design/mod-tables.md stays
on the shelf). Grows out of E3's checked, capped append.

| # | PR | What |
|---|---|---|
| F1 | `scripts/pack-files` | A per-pack folder under the server's data dir (`packs-data/<pack>/`). `sm.file.append(name, text)`, `sm.file.write(name, text)`, `sm.file.read(name)`, `sm.file.list()`, `sm.file.remove(name)`. Names checked (no paths, no `..`), per-file and per-pack size caps from `[scripts.files]` config, writes done behind like the store. A pack sees only its own folder |
| F2 | `scripts/pack-files-formats` | Helpers for line and key=value text (read into tables, write from tables), so packs keep data as plain text files a person can edit |
| F3 | tests + docs | Caps, refused names, two packs kept apart, a restart keeps the files. `docs/scripting.md` and a book page |

## Phase 8: the debugger on pack files

E3's debug sink becomes a use of pack files: each debug-enabled pack logs to its own folder (`packs-data/<pack>/debug/`),
or the debugger to one shared log. **File output is the default** for a pack in development: a pack that registers
with the debugger logs to its server-side file with no command typed; on-screen output stays opt-in per character.
Markers go into the same file and the `.markers` export sits beside it. Update D6's docs and the debugger book chapter.

## Order

E1 → E2 → D1 → D2 → E4 → D3 (screen) → E3 → D3 (file) → D4 → verify in game → D6 docs → War Mage feeds (merged and working: blocks everything after) → B1 → B2 →
Armsman feeds → M1 → M2 → M3 → M4 → M5 → F1 → F2 → F3 → phase 8 (debug log on pack files, file output by default) → the survey's gaps one at a time (D5 once the spawn hooks exist).
