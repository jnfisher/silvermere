# Lua scripting

silvermere can load Lua 5.4 scripts that add classes, items, shops, text and help to the
world, and that hook into the game: new commands, combat, equipment, loot, and the text
scripts' `lua` clause. Scripts are **off by default** (`scripts.enabled = false`, see
[config.md](config.md)). With them off, silvermere plays exactly as it does without
scripting.

For worked examples, see [silvermere-modules](https://github.com/jyurkiw/silvermere-modules), a separate repo of script packs:
`war-mage` (Spellstrike: casting through a weapon), `armsman` (tactics and maneuvers) and
`armsman-weapons` (items and shops, and changes to stock text blocks).

## Turning scripts on

```toml
[scripts]
enabled = true
dir = "./scripts"   # every *.lua file under it, in path order
memory_mb = 64      # all scripts together

[scripts.budgets]   # instructions per call, by tier (these are the defaults)
blow = 10000
action = 100000
event = 1000000
load = 10000000
```

Check the scripts without starting the server:

```bash
silvermere scripts check --dir scripts
```

`scripts check` loads every file against the imported world's names. It reports each
file's first error and what the scripts define. It also writes new record numbers to
`scripts/ids.lock` (see [Names and numbers](#names-and-numbers)). A script that fails to load
also stops the server's start, naming the file.

## How scripts run

- **Load:** every `*.lua` file under `scripts.dir` runs once, in path order.
  - `sm.require('lib.tables')` runs another file first and returns what it returned, as Lua's `require` does.
  - The scripts run twice: once to collect definitions, applied to the world before it loads, and once in the game, where the hooks they register are kept. `sm.define.*` is a no-op in the game, and the hook functions are no-ops while collecting definitions, so one file does both.
- **Sandbox:**
  - The libraries are `table`, `string`, `math` and `utf8`. There is no `io`, `os` or `debug`, and no coroutines.
  - `math.random` draws from the game's own seeded generator, so a seeded test replays exactly.
- **RNG_guard:** by default scripts share the game's random stream, so a script that draws takes numbers the stock game would have used, and a seeded run (`game.rng_seed`) comes out differently with the script installed. With RNG_guard on, everything a script does draws from a stream of its own: its `math.random`, and every roll the game makes for it (an extra blow, a walk's checks, the kill it deals). The game's stream then sees only the stock game's draws, so two servers on the same seed, one with the mods and one without, give the stock game the same numbers. A script can't tell which stream it has.
  - A pack switches it on at load with `sm.rng_guard()` (a seed from the OS) or `sm.rng_guard{ seed = n }` (a seed of its own, for repeatable runs). It answers `true`, or `false` on a server built without it (and `nil` while the definitions are collected, the first of the two runs, so test for `false`). Called anywhere but a file's top level, it's an error. The RNG_guard pack in silvermere-modules does this and nothing else: installing it turns the guard on, and removing it turns it off.
  - The server binary builds it in by default (its `rng_guard` feature; `crates/silvermere_rng_guard`). Built with `--no-default-features`, the call answers `false` and scripts share the game's stream.
- **Budgets:** every call into a script has an instruction budget for the kind of hook. It is counted every 100 instructions, and a call a script makes inside another spends the outer budget too. `pcall` can't catch a budget stop.

  The budgets below are the defaults. A sysop can raise or lower each in `[scripts.budgets]` ([config.md](config.md)).

  | Tier | Budget | Used by |
  |---|---|---|
  | Blow | 10,000 | `fighter`, `blow`, `hit_roll`, `crit_roll`, `damage_roll`, `dodge_roll`, `monster_choice` |
  | Action | 100,000 | commands, `can_use`, `learns_power`, `keeps_combat`, `round_order`, `monster_may_attack`, `counter`, `cast`, `swing` |
  | Event | 1,000,000 | `round_tick`, `login`, `logout`, `equip_changed`, `monster_loot`, `pet_left_behind`, `pet_died`, `owner_died`, `level_changed`, `rested`, `lua` clauses |
  | Load | 10,000,000 | loading a file |

  Some operations need at least a given tier: reading and telling work everywhere, but dealing damage, giving items or saving a value can't happen inside a Blow hook (see [The game API](#the-game-api)).
  - `sm.tier()` says which tier the script is running at: `'blow'`, `'action'`, `'event'` or `'load'`.
  - `sm.after_blow(fn)`, in a Blow hook, hands `fn` over to run at the Action tier once the attack, or the script's extra blow, is over: so a `blow` hook can throw the foe out of the room after the hit lands. Anywhere else it's an error (do the thing at once). An error in `fn` is logged as `after a blow`.
- **Errors:** a hook that errors or runs out of budget is logged and skipped. The game goes on as if the hook weren't there. After 3 budget stops in a row, the script's file is switched off. Sysops see each script's hook counts with `/scripts` and switch a file back on with `/scripts on FILE`.

## Definitions

Definitions add records to the world in memory, before it loads. The database is never changed. Remove a script and its records are gone at the next start.

```lua
sm.define.class{ id = 'war_mage', number = 16, name = 'War Mage', hp = '5-9', exp = 220,
  magic = 'Mage-1', fighting = 4, weapons = 'All', armour = 'Chainmail',
  abilities = { { name = 'Bash', value = 0 } },
  titles = { { from = 1, title = 'Apprentice Recruit' }, { from = 5, title = 'Recruit' } } }

sm.define.item{ id = 'throwing_axe', like = 75, name = 'throwing axe',
  weapon_type = 'OneHandSharp', mindmg = 2, maxdmg = 10, speed = 1050,
  abilities = { { name = 'BackstabMin', value = -15 } }, tags = { 'thrown' } }

sm.define.item{ change = 926, tags = { 'thrown' } }            -- a stock item, tagged
sm.define.shop{ change = 10, items = { sm.id.item('throwing_axe') } }
sm.define.spell{ id = 'flametongue', like = sm.stock.spell('blur'), name = 'flametongue',
  short = 'ftng', level = 3, mana = 6, duration = 60, minval = 0, maxval = 0,
  abilities = { { name = 'Dodge' }, { name = 'DescMsg', value = sm.id.message('ftng_end') } } }
sm.define.text{ replace = 9468, text = '20:message 1434:lua gavel_or_nothing\n...' }
sm.define.message{ id = 'greeting', texts = { 'Hello.', '', '' } }
sm.define.help{ words = 'War Mages', text = 'War Mages fight with weapon and spell...' }
sm.define.room{ change = { map = 1, room = 2150 }, room_type = 'Normal', minlevel = 0, maxlevel = 0 }
sm.define.room{ id = 'road_1', map = sm.id.map('road'), name = 'The Old Trade Road',
  desc = 'A rutted road runs west from the city gate.',
  exits = { east = { map = 1, room = 47 }, west = 'road_2' } }
sm.define.monster{ id = 'orc_thief', name = 'orc thief', level = 4, exp = 30, maxhp = 38,
  desc = 'A wiry orc in a patched leather jerkin, its eyes always on your purse.',
  gender = 'he', alignment = 'chaotic evil', ac = 12, dr = 2, energy = 900 }
```

- **What a definition is for:**
  - `id = 'name'` makes a new record, numbered from `ids.lock`. `number = n` pins the number.
  - `change = n` changes a record already in the world: only the fields given.
  - `like = n` starts a new record as a copy of record `n`.
- **The kinds:**
  - **Items:** the fields are `name`, `desc` (up to 6 lines), `cost`, `currency` (`Copper`, `Silver`, `Gold`, `Platinum` or `Runic`: what `cost` is in), `weapon_type`, `mindmg`, `maxdmg`, `speed`, `accuracy`, `strreq`, `weight`, `limit`, `ac`, `dr`, `classes` and `abilities`.
  - **Spells:** a new spell needs `like`. The fields are `name` (up to 29 characters), `short` (the command word, up to 5), `desc` (up to 2 lines of 50), `level`, `mana`, `energy`, `diff`, `duration` (rounds), `minval`, `maxval`, `levelcap`, `magery`, `magelvl`, `msgnum` (the cast texts' message) and `abilities`. A given `abilities` list replaces the copied spell's whole list; `{}` clears it. A lasting spell holds its slot only through an effect ability: a buff whose work is all in scripts can carry `Dodge` with a value range of 0. The ending line is the `DescMsg` message's first text.
  - **Shops:** `items` are added to the shop's free slots. A changed shop keeps its stock; a new shop (`like`) starts empty.
  - **Text blocks:** `sm.define.text{ replace = n }` replaces a stock block's whole text. `id` makes a new block.
  - **Help:** a topic with the same `words` as a stock topic replaces it.
  - **Rooms:** `change = { map = m, room = r }` changes a room of the world, by number (room names aren't unique). `id = 'name', map = m` makes a new room (see [New rooms and maps](#new-rooms-and-maps)). The fields are:
    - text: `name` (up to 52 characters), `desc` (one paragraph, or a list of up to 7 lines of 70; the lines not given are cleared), `mapfile` (up to 12 characters);
    - `exits`: `{ west = 'road_2', east = { map = 1, room = 47 }, north = false }`, below;
    - kind: `room_type` (`Normal`, `Shop`, `Arena`, `Lair`, `Hotel`, `Colliseum`, `Jail`, `Library`), `flags`, `light`, `shopnum`, `ganghouse` (`None`, `Red`, ... `Black`);
    - spawning: `mongroup`, `minlevel`, `maxlevel`, `genmonster`, `specmon`, `maxmonsters` (up to 15), `regendelay`, `areamax`, `ctlroom`;
    - spells and text: `roomspell`, `picktrap`, `cmdtext`, `protmsg`;
    - `deathroom`, `huproom` and `placed` (up to 10 item numbers);
    - hooks: `on = { before_enter = function(ctx, p) ... end, tick = ... }`, the room's own [room hooks](#room-hooks).

    `flags` is a list of `Protected`, `Patrol`, `Cleanup`, `EntrySpell` and `GangHouse`, and replaces those five; the game's own flags (owned, specific monster alive) are kept. A number naming another record (a shop, spell, text block, monster, item, or a room on the same map) must name one in the world or defined earlier; 0 clears it. `genmonster` and `specmon` may also name a monster a script defines, before or after its definition (`genmonster = sm.id.monster('orc_thief')`). Several changes to one room apply in load order, each over the last. The room's live state (its monsters, floor items, last kill) is never touched.
  - **Monsters:** see [New monsters](#new-monsters).
- **Tags:** `tags = { 'thrown' }` puts script-only labels on a record. Hooks read them with `sm.item(n):has_tag('thrown')`.

### New rooms and maps

```lua
local MAP = sm.id.map('old_trade_road')          -- 18 the first time, and kept
sm.define.room{ id = 'road_1', map = MAP, name = 'The Old Trade Road',
  desc = 'A rutted road runs west from the city gate. ...',
  exits = { east = { map = 1, room = 47 }, west = 'road_2' } }
sm.define.room{ change = { map = 1, room = 47 }, exits = { west = 'road_1' } }
```

- **A new map:** `sm.id.map('name')` gives the name a map number: the lowest from 18 up (maps 1-17 are the game's and its add-ons') that neither the world nor `ids.lock` uses. The lock keeps it, so the map keeps its number when other packs come and go.
- **A new room:** `id` and `map` make a room, on a new map or one of the world's. Its number is kept in the lock as `room pack:road_1 = 18/1`: the next free number on the map, after the world's highest room there and every room the lock has given on it. `sm.id.room('road_1', map)` gives the number of a room a script defines, before or after the definition. A new room starts empty: no exits, monsters or spawning but what its definition gives.
- **Reading the next numbers:** `sm.map.next()` is the map number the next new map would get, `sm.map.next_room(map)` the room number the next new room on `map` would get, and `sm.map.exists(map)` whether the world has the map. Reading takes nothing. They read the world as it is: when the scripts run again for play, their own maps and rooms are in it.
- **Exits:** `exits` takes the directions by name, long or short (`north`/`n`, ... `northwest`/`nw`, `up`/`u`, `down`/`d`). Each is:
  - a room's name, as `sm.id.room` takes it: a room some script defines with `id`;
  - `{ map = m, room = r }`: a room of the world or a new one;
  - `false`: no exit there;
  - `{ to = <one of the above>, type = '...', <settings> }`: an exit of a type, below.

  An exit to a room on the same map is a plain exit. One to another map is a Map Change exit. Exits name only the way out of this room: give the other room its way back.

- **Exit types:** a typed exit gives `type` and that type's settings by name. A setting left out is 0, as in a stock exit: open, armed, none. Messages and items are numbers or `sm.id` names and must exist; a misspelt setting or a setting the type doesn't take is refused.

  | `type` | settings |
  |---|---|
  | `normal`, `spell`, `ticket`, `user_count`, `block_guard`, `delay` | none |
  | `map_change` | none: the map is `to`'s, which must be another map's room |
  | `key` | `key` (item, needed), `lock`, `pick_bonus`, `open_steps` |
  | `door`, `gate` | `lock`, `bonus` (added to the bash and pick chances; above 0 it never locks), `open_steps`, `key` (item) |
  | `item` | `item` (needed), `refused` (message without it), `message` (message with it) |
  | `toll` | `gold` |
  | `action` | `message` |
  | `hidden` | `search` (`true`: found by searching), `search_bonus` (-100 to 100, below), `blocks` (0 to 10: blocks a remote action takes away), `any_order` (`true`: they go in any order), `opened` (message when the last block goes), `name` (message naming it among the exits) |
  | `trap` | `damage`, `state`, `message` (when it springs), `disarm_failed` |
  | `spell_trap` | `spell` (needed), `state`, `disarmed` (message), `message` (when it springs) |
  | `text` | `words` (needed: the message whose texts are the words that work), `message` (on the way through) |
  | `remote` (or `remote_action`) | `words` (needed), `exit` (needed: the direction of `to`'s exit it works on), `action` (0 to 10: 0 takes every block, n takes block n), `message`, `item` (carried, loses a charge) |
  | `class` | `only` or `barred`: a class |
  | `race` | `only` or `barred`: a race number |
  | `level` | `min`, `max` (0 none) |
  | `alignment` | `min`, `max`: evil points |
  | `timed` | `message` (opening, closing and refusal texts), `steps` between swaps, `state` |
  | `cast` | `spell` (cast first), `after` (cast after any attempt), `message`, `look` (message LOOK shows instead of the room) |
  | `ability` | `ability` (needed, by name: `'stealth'`), `min`, `max`, `refused` (message) |

  `lock` is `'open'`, `'closed'` or `'locked'`. A trap's `state` is `'armed'`, `'disarmed'`, `'hidden'`, `'armed_throws'` or `'disarmed_throws'`; a timed exit's is `'open'` or `'closed'`. Only a plain or `map_change` exit leads to another map.

  `SEARCH <direction>` finds a hidden exit with `search = true` when a roll of 0 to 100 comes under the searcher's perception less 15, plus the exit's `search_bonus`, and never less than 3 in 100. A negative bonus hides it better: −30 for a well-hidden door, −100 for one found only by that 3 in 100. 0, the default and every stock exit's, keeps the usual chance. The bonus is kept beside the room's record rather than in it, so it holds for the defined room alone.

  A door or gate is one door seen from two rooms: the far room needs the matching door back, so that opening, locking and picking it changes both sides. A remote action's `to` is the room whose exit it works on, often its own room:

  ```lua
  sm.define.room{ change = { map = 1, room = 1442 }, exits = {
    down  = { to = { map = 1, room = 1450 }, type = 'hidden', blocks = 1,
              opened = 1263, name = 1264 },
    north = { to = { map = 1, room = 1442 }, type = 'remote', words = 8319,
              action = 1, exit = 'down', message = 8336 } } }
  ```
- **Descriptions:** a string `desc` is one paragraph. The definition breaks it into lines of up to 70 characters at the spaces, and a paragraph that needs more than 7 lines is an error. Don't indent: the game indents a description 4 spaces when it shows it, and joins its lines into one paragraph. A list of lines is kept as it is.
- **Live state:** a new room's monsters, floor items and last kill last until the server stops. They aren't saved, since the database has no such room.
- **Removing the pack:** its rooms are gone at the next start, and its changes to the world's rooms with them.

### New monsters

`sm.define.monster{ id = 'orc_thief', ... }` makes a new kind of monster from scratch. A pack spawns it with `sm.room.spawn(map, room, { monster = sm.id.monster('orc_thief') })`, or a room names it as its `genmonster` or `specmon`. Stock monsters can't be changed yet (`change` is refused).

| Field | Default | What |
|---|---|---|
| `name` | required | 1-29 characters. |
| `level` | required | 1 to 1000. Experience for a kill is `exp` × `level`. |
| `maxhp` | required | Hit points, 1 to 32767. |
| `exp` | 0 | Experience per level (above). |
| `desc` | empty | One paragraph, broken into lines of up to 70 characters, at most 4; or a list of up to 4 lines. |
| `gender` | `It` | `It`, `He` or `She`. |
| `alignment` | `Neutral` | `Good`, `Evil`, `Chaotic Evil`, `Neutral`, `Lawful Good`, `Neutral Evil`, `Lawful Evil`. |
| `montype` | `Lair` | How it generates and where it may wander: a name (`Lair`, `Wanderer`, `NPC`, `Living`, `Random`, `Guard`, `Group1` to `Group32`, `Quest`, ...) or its number. It wanders only into rooms whose `mongroup` is its type's number. |
| `genindex` | 0 | Its place in its group's generation. |
| `energy` | 1000 | Energy a combat round. |
| `hpregen` | 0 | Hit points regained a slow tick. |
| `ac`, `dr`, `magicres` | 0 | Armour, damage resistance and magic resistance. |
| `bsdefense` | 0 | Defence against backstab, 0 to 255. |
| `followpct` | 0 | Percent chance it follows a player, 0 to 100. |
| `charmlvl`, `charmres` | 0 | The player level needed to charm it, and its resistance to charming. |
| `undead` | `false` | Whether "Kill Dead" affects it. |
| `maxalive`, `regenhrs` | 0 | The most alive at once (0: no limit), and hours before it regenerates. |
| `weapon`, `wornitem` | 0 | Items, from the world or defined by a script: its weapon, and an item whose abilities it has. |
| `abilities` | none | Up to 10, as for classes. |
| `tags` | none | Script-only labels. |
| `attacks` | none | Up to 5 attacks, below. |
| `items` | none | Up to 10 items it may carry: `{ item = n, pct = 50, uses = 3 }`. Each is carried by its own percent chance when it spawns, and dropped when it dies. `item` is a world item or one a script defines. |
| `arrivemsg` | game's | A message for its arrival: the first text, two `%s`. Without `namelist` they are where it came from (`the north`, or `nowhere` when it spawns) and its name; with `namelist`, its name then where it came from (the stock game's order). |
| `deathmsg` | none | A message whose third text everyone in the room sees when it dies. |
| `talktext` | none | A text block for ASK: lines of `KEYWORD:textnumber` (the answer's block), its `link` the greeting. |
| `namelist` | none | A text block of random names, one a line: `B:sly` puts a word before its name (`sly orc thief`), `A:...` after it, `F:...` replaces it, `N:` keeps it. The game walks the lines and stops at each with a 1-in-10 chance, so the last line is the likeliest. |
| `cash` | none | The most coins it carries: `{ silver = 20, gold = 2 }` (`copper`, `silver`, `gold`, `platinum`, `runic`). Each spawn carries from 0 to that many of each, dropped when it dies. |

```lua
sm.define.message{ id = 'stab',
  texts = { '%s stabs you for %d damage!', '%s stabs %s for %s damage!', '' } }
sm.define.monster{ id = 'orc_thief', name = 'orc thief', level = 4, maxhp = 38,
  attacks = {
    { pct = 70, accuracy = 20, min = 2, max = 7, energy = 300, hitmsg = sm.id.message('stab') },
    { pct = 30, min = 1, max = 3, energy = 200 },
  } }
```

- **`pct`** (required) is the attack's own percent chance of being the one used for a blow. The attacks' `pct` must add up to 100.
- **`energy`** (required) is what one blow costs, out of the monster's `energy` a round.
- **`min`, `max`** are the damage range (0 by default), and **`accuracy`** its accuracy (0).
- **`hitmsg`, `defmsg`, `missmsg`** name messages (`sm.define.message`, or stock ones) for a hit, a blow armour deflects or the player dodges, and a miss. Without them the game uses its own wording. A hit message's first text goes to the player (`%s` the monster, `%d` the damage), its second to the room (`%s` the monster, `%s` the player, `%s` the damage).
- **`kind`** is `normal`, the default and the only kind for now: spell and rob attacks are refused until monster spells are planned.

Spells, random-event text and groups aren't supported yet: a definition that gives them (`spells`, `createspell`, `deathspell`, `randtext`, `group`, `grouprole`, `maxfollow`) is refused with a clear error, not silently cut down. `arrivemsg`, `deathmsg`, `talktext` and `namelist` name records a script defines (`sm.id.message('...')`, `sm.id.text('...')`), before or after their definitions, or stock ones.

A script's monster is in the world, not the database: its count alive and last kill time aren't saved, and start fresh each time the server starts. Remove the pack and the kind is gone at the next start.

### Names and numbers

Characters store their class and items by number, so a scripted record's number must never change.

- `sm.id.item('throwing_axe')` returns the name's number. The first time a name is used, it gets a new one: classes from 16, items from 9000, shops from 900, spells from 2000, monsters from 9000, text blocks and messages from 20000.
- The numbers are kept in `scripts/ids.lock`. Commit that file with the scripts. A removed name keeps its number there, so it is never given to another record.
- Maps and rooms are named too, with `sm.id.map` and `sm.id.room` ([New rooms and maps](#new-rooms-and-maps)).
- `sm.stock.item('long sword')` looks up a stock record by name, for any kind (`class`, `item`, `shop`, `spell`, `monster`, `text`, `message`). Two stock records with the same name are an error that lists their numbers; use the number then.

### Packs

A pack is a folder of scripts under `scripts/packs/<name>/` with a `pack.toml` at its top. It loads like any other scripts (every `*.lua` under `scripts.dir`), with two differences: its record names are its own, and silvermere checks its manifest first.

```toml
name = "armsman"               # the folder's name
version = "1.2.0"
description = "The Armsman: tactics and maneuvers"
requires = ">=1"               # the script API versions it works with; ">=1, <3" for a range
depends = ["armsman-weapons"]  # other packs it needs
origin = "github.com/jyurkiw/silvermere-modules"  # the repository that publishes it

[settings]                     # the pack's own settings, any TOML
change_rounds = 5
[settings.bonus]
per_level_pct = 4
```

- **Its origin:** `origin` names the repository that publishes the pack, as `host/path` with no scheme (`github.com/jyurkiw/silvermere-modules`, `bitbucket.org/them/their-mods`). It's optional, and for now only recorded: [design/pack-namespaces.md](../design/pack-namespaces.md) plans to name packs by it.
- **Fields and server versions:** a `pack.toml` field this build doesn't know is refused, naming the field, so a pack that adds a new field needs a silvermere that knows it. `origin` is read from the release after 1.2.0; silvermere 1.2.0 and earlier refuse a pack that has it (`unknown field origin`).
- **Its settings:** `sm.settings()` returns the calling pack's `[settings]` as a Lua table: strings, numbers, booleans, lists (arrays) and tables, with dates as text. A sysop changes a pack's numbers there without touching its scripts. Each call returns a fresh copy, so changing it changes nothing. It works at load time and in hooks. A loose script gets an empty table. `sm.settings('armsman')` reads another pack's settings. The settings are read at start, with the scripts, so a change takes a restart (or a script reload).
- **Its own names:** `sm.id.item('throwing_axe')` in a file of the `armsman-weapons` pack is `armsman-weapons:throwing_axe` in `ids.lock`. Two packs can each name a record the same. A pack names another's record in full: `sm.id.item('armsman-weapons:mjolnir')`. A script's pack is the folder it's in, worked out at each call, so a hook that names a record during play gets its own pack too.
- **Moving a loose script into a pack** keeps its numbers. The first time a pack asks for a name the lock only has bare (`class armsman = 21`), the pack takes it over (`class armsman:armsman = 21`), so characters keep their class and items. A bare name a loose script still uses stays with it.
- **The checks:** before any script runs, at start and in `scripts check`, each folder under `scripts/packs/` must have a `pack.toml` whose `name` is the folder. `requires` must include this build's script API version (1), and every pack in `depends` must be installed. Any problem stops the start, naming the pack.
- `scripts check` lists the packs it loaded, with their versions. It also warns about each pack edited since `scripts install` or `scripts update` wrote it (its files no longer match the checksum in `scripts/packs.lock`), and each pack the lock lists with no folder. The server's start logs the same warnings. Neither stops for them: an edit can be deliberate, but `scripts update` replaces it.

#### Installing packs

```bash
silvermere scripts install jyurkiw/silvermere-modules:armsman   # a folder of a GitHub repo
silvermere scripts install gitlab.com/me/packs:loot@v2.0.0      # another host, at a tag
silvermere scripts install http://pi.lan:3000/me/classes        # a self-hosted Gitea or Forgejo
silvermere scripts install https://example.com/armsman.tar.gz   # an archive link
silvermere scripts list
silvermere scripts update armsman                               # to its newest release
silvermere scripts update armsman@v1.2.0                        # to a tag, branch or commit
silvermere scripts update --yes                                 # every pack, without asking
silvermere scripts remove armsman
```

- **A source** is `[host/]owner/repo[:folder][@ref]`. With no host it's `scripts.packs.default_host` (GitHub). With no folder the whole repository is the pack. With no ref it's the newest release tag, or the default branch when the repository has no tags. GitHub, GitLab, Bitbucket, Gitea and Forgejo are known; a self-hosted host is recognised by asking it, or named under `[scripts.packs.hosts]` with its `kind` and a `token_env` for private repositories (see [config.md](config.md)).
- **What `install` does:** it downloads the archive once, unpacks the pack and each pack in its `depends` (a folder beside it in the same repository first, else the `source` the manifest gives) into `scripts/packs/<name>/`, then runs the same check as `scripts check`. If anything fails, the new folders are removed and nothing changes. Otherwise it writes the packs to `scripts/packs.lock` (full URL, ref, commit, checksum) and their new names to `ids.lock`. A pack already installed is refused. Restart the server to load what was installed.
- **What's unpacked:** `.lua` files, `pack.toml`, and text files such as README and LICENSE. A path that would land outside the pack's folder stops the install, as does an archive over 64 MiB.
- **Plain `http://`** works, with a warning: anyone between you and the host can change what you get.
- **`scripts list`** shows each pack's version, ref, commit and source, and flags a pack edited since it was installed, one copied in by hand (not in `packs.lock`), and one whose folder is gone.
- **`scripts update`** fetches each pack again from the source in `packs.lock`: its newest release tag, the default branch's head when it has no tags, or the ref after `@`. It shows the version and commit change and each file added (`+`), changed (`~`) or removed (`-`), warns when the pack was edited since it was installed (those edits are replaced), and asks before applying (`--yes` doesn't ask). A new pack the update needs is installed with it. The check runs as for `install`; if it fails, the old folders come back and neither lock file changes. Only packs in `packs.lock` can be updated: install a hand-copied pack with `scripts install` first.
- **`scripts remove`** deletes a pack's folder and its `packs.lock` entry. It refuses while another installed pack depends on it, and while characters in the database have its classes, carry, wear or wield its items, or have an account at its banks; it names them. `--force` removes it anyway, and those characters keep numbers that point at nothing. It also refuses when the scripts left would fail the start check, such as a loose script naming one of its records. Its numbers stay in `ids.lock`, so installing it again gives characters back what they had.
- A pack can still be copied into `scripts/packs/` by hand, and `scripts remove` removes one of those too.

#### Finding packs

```bash
silvermere scripts search            # every pack in the registries
silvermere scripts search arm        # every pack with "arm" in its name
silvermere scripts search "war*mage"
```

`scripts search` looks through the module registries and prints each matching pack with the source that installs it. A **registry** is a git repository whose packs sit in category folders: `abilities`, `classes`, `items`, `monsters`, `quests`, `races`, `systems`, `tools` and `zones`, each pack a folder with a `pack.toml` (`classes/armsman/pack.toml`). A pack may sit deeper in its category (`abilities/spells/invisibility/pack.toml`), but not inside another pack's folder. Other top-level folders are ignored. A pattern matches the pack's own folder name and its `pack.toml` name, not the folders above it. Each registry is read at the ref `install` would use: its newest release tag, else its default branch.

The registries are listed in `module_registries.toml`, in the folder holding `silvermere.toml`, and searched in that order:

```toml
silvermere-modules = "https://github.com/jyurkiw/silvermere-modules"
home = "http://pi.lan:3000/jeff/modules"
```

With no such file, `https://github.com/jyurkiw/silvermere-modules` is searched. Hosts are handled as for `install`, so a self-hosted one or a private repository may need `[scripts.packs.hosts]`. Packs with the same name in two registries are both listed; the pattern matches names only, and nothing checks whether a pack suits this server until it's installed.

## Hooks

`sm.on(event, function ... end)` registers a hook. Hooks run in the order they registered.

| Event | Arguments | Return |
|---|---|---|
| `login` | player | — |
| `logout` | player (still in the game) | — |
| `round_tick` | none: walk `sm.players()` | — |
| `equip_changed` | player | — |
| `can_use` | player, item number, `"wear"` or `"wield"` | `false` refuses with the stock line; a string refuses with that line |
| `fighter` | attacker, defender, `a`, `d`, move | change `a` and `d` in place (below) |
| `blow` | attacker, defender, `b`, move | set `b.damage` to change a hit's damage. A hit brought to 0 becomes one the armour stopped |
| `hit_roll` | attacker, defender, `r` | change `r` in place: the hit roll ([roll hooks](#roll-hooks)) |
| `crit_roll` | attacker, defender, `r` | change `r` in place: whether a hit is a critical |
| `damage_roll` | attacker, defender, `r` | change `r` in place: the damage rolled |
| `dodge_roll` | attacker, defender, `r` | change `r` in place: whether the defender dodged |
| `struck` | player, monster, `b`, move | — (a blow of the player's round landed, was told and left the monster alive; Action tier, so `m:damage` may follow it with a line of its own) |
| `monster_choice` | monster, player | a number added to the odds of the monster attacking that player. Players with a positive number are rolled first (highest first), so a taunt isn't lost to another player's earlier roll; the rest keep the shuffled order |
| `counter` | player, monster, outcome, damage, killed | — (a counter queued with `p:counter{}` was made) |
| `cast` | player, target or nil, spell number, `c` | change `c` in place (below); `false` cancels the cast |
| `cast_done` | player, target or nil, spell number, `r` | — (after the cast went off, below; Action tier) |
| `swing` | player, monster, blow number (1, 2, ...) | `false` ends the auto-combat round before this blow, with its energy spent |
| `round_order` | player in auto-combat, before each combat round | a number: above 0 makes the player's round before the monsters' round and every other player's, highest first (ties in the ring's order), after backstabs. 0, nil or no hook leaves the stock order: a 60% roll puts the players before the monsters, in the order they joined the fight. The highest number any hook answers counts |
| `monster_loot` | monster, killer or nil, pet or nil | — (drop more with `m:drop(item)` or `sm.loot.drop`). A pet's kill names its owner as the killer, and the pet third |
| `pet_died` | owned monster, killer (a monster, a player) or nil | — |
| `pet_attacked` | owned monster, attacking monster | — (Action tier: may set the pet on it) |
| `owner_attacks` | player who owns monsters, the monster they started attacking | — (Action tier) |
| `owner_attacked` | player who owns monsters, the monster attacking them (each round) | — (Action tier) |
| `owner_died` | player who owns monsters, a list of their monsters | — (before they wake elsewhere) |
| `monster_may_attack` | monster, player, `"free"` or `"watching"` | `false` holds the monster back; anything else leaves it to the game's rules ([fighting](#fighting)) |
| `pet_refuses` | player, owned monster, `"attack"`, `"cast"`, `"rob"`, `"use"` or `"give"` | a string: the line the player is told instead of the engine's ([players and pets](#players-and-pets)) |
| `pet_left_behind` | owned monster, owner or nil | `true` keeps it where it is; otherwise it's despawned ([owned monsters](#owned-monsters)) |
| `rested` | resting player, on each rest heal tick (every 21 seconds while resting, hurt or not) | — |
| `level_changed` | player, old level, new level | — (after training to a new level, or a sysop's `tweak level`; a pack can change what the player's pets get with the level. Levels lost on entry, for experience a character no longer has, happen before `login`, which sees the new level) |
| `learns_power` | player, spell number | `false` keeps that Kai power out of the player's book. Asked as TRAIN gives a Kai class the powers of its level, once for each power of the level or below that isn't in the book yet, so a power kept out is asked about again at the next TRAIN. Without it every Kai class learns every Kai power: a pack with a Kai class of its own answers it to keep its powers to its class, and other classes' powers from it |
| `keeps_combat` | player, spell number | `true` keeps the player's auto-combat on through a typed CAST or INVOKE of that spell (or its short name typed alone). Without it every typed cast stops auto-combat (`*Combat Off*`), as stock does, and the player types ATTACK again. The cast still costs its energy, so a power meant to be used mid-fight with no lost blows has energy 0 |

- **The attacker and defender** are player or monster handles. `move` is the blow's kind in lower case (`"attack"`, `"backstab"`, `"kick"`, ...).
- **`fighter`'s `a` and `d`** hold the numbers the blow is rolled from: `av`, `dv`, `defalign`, `dr`, `energy`, `mindmg`, `maxdmg`, `dodge`, `crit`, `defmod`, `hit_pct` (added to the hit chance, which stays within 10–99) and `fast_bonus`. Lucky crits (a critical's damage rolled again, the best kept) are the commons pack's `commons.combat.lucky_crits`, on the [roll hooks](#roll-hooks).
- **`struck`'s `b`** has the hit's `damage` and `critical`. Damage that kills the monster ends the round as the blow's own kill would.
- **`blow`'s `b`** has `outcome` (`"hit"`, `"miss"`, `"dodged"`, `"nodamage"`), `damage` and `critical`.

### Pack events

A pack can declare events of its own for other packs to hook, the way they hook the engine's ([design/module-hooks.md](../design/module-hooks.md)):

```lua
-- packs/war/war.lua: declares the event and keeps the function that fires it
local front_moved = sm.event{ name = 'front_moved' }
front_moved(front)                      -- from any hook, later

-- packs/scout/scout.lua: any pack subscribes, before or after the event is declared
sm.on('war:front_moved', function(front) ... end)
```

- **The name** is the declaring pack's name, `:`, and the event's name (lower-case letters, digits and `_`). A loose script's events are `scripts:name`. Declare events while the script loads: `sm.event` at any other time is an error, and so is declaring one twice.
- **Firing** is only through the function `sm.event` returns, so only the declaring pack fires its events. Subscribers run in the order they registered, with the arguments given.
- **`returns`:** `'none'` (the default) ignores what subscribers return; `'first'` stops at the first one that returns something other than nil and gives that back; `'edit'` calls every subscriber with tables they change in place, as `fighter` does. An event nobody subscribes to returns nil at once.
- **A subscriber that fails** is logged and skipped, and the rest still run. Subscribers run inside the hook that fired the event, under its budget and tier.
- **Nesting:** an event fired from inside a subscriber is fine, to a depth of 8; deeper, it isn't fired and a warning is logged.
- **Discovery:** `sm.events()` lists every declared pack event, and `sm.events('war')` only one pack's, sorted by name. Each entry has `name` (`'war:front_moved'`), `pack`, `event` (`'front_moved'`) and `returns`. Events are listed once their pack has loaded.
- **`sm.listening(event)`** says whether anything subscribes to an event, a pack's or the engine's (`'login'`). It's cheap: check it before building text or tables nobody will see.

### The clock

`sm.now()` is the server's clock: Unix seconds, UTC, the time of the input or tick being handled.

### Debug files

`sm.debug_write(name, line)` appends a line to a server-side file for watching what a script does: `<data_dir>/logs/debug/<pack>--<name>.log`, so each pack writes only its own files (a loose script's are `scripts--<name>.log`). The sysop turns it on with `[scripts.debug]` ([config.md](config.md)); off, it writes nothing and returns false, so a pack can leave its debug lines in. It returns true when the line was written.

- **Each line** starts with the time it was written, UTC (`2026-12-15T08:00:00Z spawned an orc`).
- **The name** is 1-48 lower-case letters, digits, `_` and `-`; anything else (a path, say) is the script's error.
- **The cap:** a file that would grow past `scripts.debug.file_kb` becomes `<name>.log.1`, replacing the last one, and a new file starts.
- **Writing is done at once,** on the game's own thread: fine for debugging, but don't log every blow on a live server.

### Roll hooks

`hit_roll`, `crit_roll`, `damage_roll` and `dodge_roll` see a blow's rolls one at a time, as the game makes them, and may change each before it takes effect. They fire for every blow: a player's, a monster's (on a player or a monster), a player's on a player, and a script's extra blow.

- **The numbers are the game's.** Each hook runs after its roll is drawn, never in its place, so hooks that change nothing leave a fight roll for roll as the stock game's. A hook that changes a result changes what follows in that blow as the game would have it: a miss made a hit goes on to the crit, damage and dodge rolls, and those draw numbers a miss wouldn't have.
- **`r`** has `move` (the blow's kind in lower case) and `extra` (`true` for a script's extra blow, so a hook can leave those alone), and:

  | Hook | Reads | May set |
  |---|---|---|
  | `hit_roll` | `roll` (1–99), `chance` (it hits under it) | `chance` (0–100), or `hit = true / false` whatever the roll |
  | `crit_roll` | `chance` (percent), `critical` | `critical`. A critical's damage runs from twice to four times the weapon's most |
  | `damage_roll` | `damage` (in `min`–`max`, the critical's range for one), `min`, `max`, `critical` | `damage` (0–100,000), before the defender's damage resistance comes off |
  | `dodge_roll` | `chance` (0 for a defender who can't dodge), `dodged` | `dodged` |

- **A missed blow** is offered only its `hit_roll`, and a blow that hits the `crit_roll`, `damage_roll` and `dodge_roll` in that order.
- **A blow that isn't made** is offered to nobody: a round ends on a blow the attacker's energy can't pay for, which is rolled as the game rolls it and then dropped.
- **A hook drawing numbers** (`math.random`, to roll again) takes them from the game's stream, unless the RNG_guard pack is on ([how scripts run](#how-scripts-run)).
- Blow tier: they may read and change the roll, nothing more.

### Changing a round: `cast` and `swing`

These two hooks change the round the game makes. They don't replace it.

- **`cast`** fires before a player's cast is rolled, by hand or in auto-combat. Item and chained casts don't fire it.
  - `c.chance_add`: points added to the success chance (start 0).
  - `c.energy` and `c.energy_if_failed`: what the cast costs from the round's energy when it succeeds, and when it fails or is resisted (start: the spell's energy). With less in the pool than `c.energy`, the cast waits for the next round.
  - `c.then_melee`: in auto-combat at a monster, the round goes on with weapon blows on the energy left. Those blows don't cost the after-casting extra, and the player's auto-combat stays on the spell.
  - For reading: `c.auto` (an auto-combat cast), `c.at` (`"monster"`, `"player"`, `"room"`, `"item"`), `c.blow_energy` and `c.fast_bonus` (what the player's next weapon blow would cost, and the critical chance its speed adds).
  - Returning `false` cancels the cast with nothing spent. In auto-combat at a monster, the round is a melee round instead; by hand, the cast is refused without a word, so the script says why.
  - Each hook gets its own `c`, and their changes add up in the order the hooks registered.
- **`cast_done`** fires after a player's own cast went off, by hand or in auto-combat: a success, a failed roll or a resist. It doesn't fire for a cast that was refused or cancelled, for a hand cast that only started auto-combat (the cast comes in its round), or for item and chained casts.
  - `r.outcome`: `"success"` (the full mana was spent) or `"failed"`.
  - `r.damage`: the hit points a monster target lost; `r.killed`: whether the target died (its handle can't be read then); `r.auto`: an auto-combat cast.
  - `r.rolled`: the strength a cast at one monster rolled, before the monster's resistance, the caster's spell damage bonus and the monster's hit points cut it (0 for any other cast, and for a failure or a resist).
- **`swing`** fires before each weapon blow of a player's auto-combat round at a monster. Returning `false` ends the round there, with its energy spent: a script makes blows of its own (`p:extra_blow`) and returns `false` to have them be the round.

The War Mage's Spellstrike is a `cast` hook: it prices the cast from `c.blow_energy`, moves the speed bonus to the cast chance and sets `c.then_melee`. The Armsman's Sweep is a `swing` hook on blow 1.

### Room hooks

A room hook runs when someone enters or leaves a room, on the room's tick, and before a monster spawns there. Register one with `sm.room.on`, or with `on = { ... }` in the room's definition ([design/rooms.md](../design/rooms.md)):

```lua
-- the Newhaven arena: nobody above level 3 walks in
sm.room.on('before_enter', { map = 1, rooms = { 2150 } }, function(ctx, p)
  if p.level > 3 then return 'The arena master waves you away.' end
end)
```

- **The filter** must name a map, `map = 1` or `maps = { 1, 2 }`, so no hook runs for the whole world. It may also give `rooms = { 2150, 2155 }`, `room_type = 'Lair'`, and `who = 'player'` or `who = 'monster'`. A hook runs only for a room every part of its filter takes.
- **The events**, each called as `fn(ctx, who)`, where `who` is the player's or monster's handle:

  | Event | When | Return |
  |---|---|---|
  | `before_enter` | before a player walks in; before any other arrival too (a teleport, a summons, `sm.room.move`, a respawn), with `ctx.forced` | `false` refuses a walk; a string refuses it with that line. A forced arrival can't be refused |
  | `before_exit` | before a player walks out, ahead of the exit's own checks | as `before_enter` |
  | `after_exit` | after the move, every way out | — |
  | `after_enter` | after the move, every way in | — |
  | `tick` | each combat round, once for each hooked room with a player or monster in it; `who` is nil. A `who` filter ticks only rooms with a player (or a monster) in them | — |
  | `before_spawn` | before a monster is made in the room, once the spawn's own rules allow it; `who` is nil, and a `who = 'monster'` filter takes it | — (set `ctx.arrive`, below) |

- **`ctx`** has `event`; `room` (`{ map, room }`, the hooked room); `from` (on entering) or `to` (on leaving), the room on the other side; `how` (`"walk"`, `"teleport"`, `"death"` for the way out of the room a player died in, `"respawn"` into the death room); `forced`; `dir` (`before_exit`: `"north"`, ...); and `who = { kind, id }`.
- **`before_spawn`** gets `ctx.reason`, why the monster is made (`"pass"` the spawn pass, `"lair"` a Lair filling as a player walks in, `"specmon"` the room's own monster, `"preload"` the start-up and periodic Lair and Shop fill, `"script"` `sm.room.spawn`, `"summon"` a spell, `"sysop"`, `"action"` a stock room script), and `ctx.monster`, the kind's number. Setting **`ctx.arrive`** to a line replaces the kind's arrival line for this spawn; `%s` in it is the monster's name. Every hook for the spawn gets the same `ctx`, so a later hook sees what an earlier one set, and the last line set is used. A hook may spawn or kill in the room; the spawn then checks the room's limits again and may not happen.

  ```lua
  -- the Old Trade Road's dogs arrive at their carcass
  sm.room.on('before_spawn', { map = 18, rooms = { 2 } }, function(ctx)
    if ctx.monster == 50 then ctx.arrive = '%s looks up from the carcass, snarling.' end
  end)
  ```
- **The after-hooks** run at the end of the event, after the lines and the room the move showed. A hook that moves someone sets off the hooks of the rooms involved in turn, and a chain of moves stops after 8 rounds, so two rooms that bounce a player between them can't hang the game.
- **Tiers:** the enter, exit and spawn hooks run at Action tier, so they may spawn, cast and move; the tick runs at Event tier.
- **Not yet:** monsters moving, spawning or leaving don't set off the enter and exit hooks (they're counted in the tick), and nor do login and logout. A teleport can't be refused: a room that must keep someone out moves them back from `after_enter`.

### Commands

```lua
sm.command{ word = 'tactic', min = 3, allow = function(p) return p.class == 21 end,
  run = function(p, words, rest)
    p:tell('Your tactic: ' .. rest)
    -- return false to let the stock command (or the next script) have the line
  end }
```

Script commands are tried before the stock commands, so a script can take over a stock word for one class (`allow`) and leave it for everyone else. A word is letters, digits and `_`, starting with a letter, `/` or `#`; `allow = function(p) return p.sysop end` makes a command for operators only (`#room`, say).

### The `lua` clause in text scripts

A text script line can call Lua: `20:message 1434:lua gavel_or_nothing`.

```lua
sm.clause('gavel_or_nothing', function(p)
  p:give(sm.id.item('incineration_gavel'))
end)
```

A clause that returns `false` stops the line, as a failed check does.

## The game API

- **Players:** `sm.player(id)`, `sm.players()` (everyone in the game), and the handles hooks are given.
  - **Fields (read-only):** `name`, `full_name`, `level`, `class`, `class_name`, `race`, `hp`, `maxhp`, `mana`, `maxmana`, `energy`, `maxenergy`, `map`, `room`, `str`, `int`, `wil`, `agi`, `hea`, `cha`, `evil`, `exp`, `weapon`, `spellcast`, `his`, `target` (the monster number of their auto-combat while it goes on, else nil), `sysop` (true for the sysop or a game operator, as the SYSOP command allows). A player who left reads `nil`.
  - **Methods:**
    - `p:tell(text)` and `p:say_room(text)`: one line to the player, or to the others in the room.
    - `p:tell(text, colour)` and `p:say_room(text, colour)`: the line in `'red'` (as the game's refusals and your blows' damage are), `'yellow'`, `'green'`, `'cyan'` or `'white'`. The colour ends with the line. Any other colour is an error.
    - `p:tell(text, { tag = 'dbg', colour = 'cyan' })`: a tagged line, which starts with `[dbg] ` exactly, for a client trigger to match (to hide it, or log it apart). A tag is 1-16 lower-case letters, digits and `_`; `colour` is as above and may be left out.
    - `p:wearing(location)`: the item worn there (`'OffHand'`, `'Head'`, ...) or nil.
    - `p:carries()`: a list of item numbers in the pack.
    - `p:give(item)`: to the pack, or to the floor when the pack is full. Returns `'pack'`, `'floor'`, or `'none'` for a limited item with no copy free.
    - `p:monsters_here()`: monster handles for the player's room.
    - `p:pets()`: handles for the monsters the player owns ([below](#owned-monsters)).
    - `p:has_spell(n)`: the rounds lasting spell `n` has left on the player, or nil.
    - `p:add_mana(n)`: mana back, never above the most. Returns what was given. An Action-tier call.
    - `p:spend_mana(n)`: takes `n` mana (Kai for a Kai class), as a spell's cost would. Returns `true`, or `false` with nothing taken when the player has less than `n`. So a command can charge for a power it does itself. An Action-tier call.
    - `p:walk(dir)`: the player walks through an exit (`'north'`, `'ne'`, `'up'`, ...) as a typed move does, with every check, line and room hook a typed move has, but made at once rather than after the move's delay. A member of a party who walks off leaves it, as a typed move does; a leader's party steps after them, every follower at once. Returns `true` and the way, or `false` and why not, the player having been told the stock line: `'held'`, `'no_exit'`, `'heavy'`, `'closed'`, `'locked'`, `'refused'` (anything else that stopped the move: an exit's rule, a room hook) or `'gone'`. An Action-tier call, and an error in a Blow hook (hand it to `sm.after_blow`) and in a `before_enter` or `before_exit` hook. The commons pack's `commons.walk` adds `on_done` and makes the hand-over itself.
    - `p:heal(n)`: hit points back, never above the most. A player at 0 hit points or below is dying or dead, and isn't healed. Returns the hit points healed. An Action-tier call.
    - `p:book()`: the player's spellbook as SPELLS and POWERS list it, sorted by level then name, a spell gone from the game left out: a list of `{ spell, level, cost, short, name }`, and whether the class is Kai. It only reads: the stock lists still write their order back to the book. The commons pack's `commons.powers.show(p, what)` lays it out as the stock list, under the pack's own name for it (`'jutsu'`).
    - `p:set_mod(name, value)` and `p:mod(name)`: standing changes, such as `'resist'`, the player's resistance to spell damage.
- **Players in combat:**
  - `p:extra_blow{ target, weapon, hit_pct, damage_pct, crit_add, dealt_pct }`: one blow outside the round. Returns `{ outcome, damage, killed, critical }`.
    - `hit_pct` changes the hit chance by that percent of it, `damage_pct` the damage range, and `crit_add` adds to the critical chance (1000 makes every hit a crit).
    - A sure blow (a flat chance to land, and no dodge) is the commons pack's `commons.combat.extra_blow(p, { hit_chance = 95, ... })`, on the [roll hooks](#roll-hooks); `hit_chance` here is an error that says so.
    - `dealt_pct` (0-100) is the share of the damage the monster takes, at least a point of a hit: `dealt_pct = 25` deals a quarter. 0 deals all of it.
    - `damage` is what the monster took, held to the hit points it had left; `critical` says whether the blow was a critical hit.
  - `p:counter{ ... }`: the same blow, made after the monster's attack ends.
- **Monsters:** `sm.monster(id)`.
  - **Fields:** `name`, `kind_name`, `number`, `level`, `hp`, `maxhp`, `ac`, `dr`, `map`, `room`, `down`, `pinned`, `hpregen` (hit points it heals every 30 seconds), `regenhrs` (the hours its kind waits to come back after a kill, 0 for none: a pack can treat a monster with a long wait as a boss), `charm_level` (the level a player needs to charm its kind; 999 and above is never). A dead monster reads `nil`. `name` is the name it's shown by, `kind_name` its kind's.
  - `m:knock_down(rounds)` and `m:stun(rounds)`: a stunned monster loses its rounds.
  - `m:damage{ amount, element, by }`:
    - `element` is one of `cold`, `fire`, `stone`, `poison`, `water` or `lightning`, cut by the monster's resistance.
    - `by` is the player who gets the kill.
    - `armour = true` cuts it first by the monster's damage resistance, as a weapon blow is (a tenth of it, never below 0).
    - Returns the damage dealt and whether it died.
  - `m:drop(item)`: leaves an item in the monster's room.
  - `m:level_value()`: its kind's stock experience value, for packs that rank monsters.
  - `m:owner()`, `m:set_owner(p)` and `m:despawn(reason)`: [owned monsters](#owned-monsters).
  - `m:attack(target)`, `m:stop()` and `m:target()`: set a monster on another, [below](#fighting).
  - `m:add_spell(n, rounds, value)`: puts lasting spell `n` on the monster for `rounds` of its rounds, as a cast would (a stock confusion, 63, makes it lose actions). `value` is the spell's strength, its maximum value when nil. A spell already on it is renewed. Returns false when its five slots are full. An Action-tier call.
  - `m:resist(element)`: its resistance to the element in percent, as `m:damage` cuts it. 100 and above lets none through.
  - `m:heal(amount)`: heals the monster, never above its maximum. Returns the hit points healed. An Action-tier call.
  - `m:walk(dir, opts)`: the monster walks through an exit, as it would on its own: the same rules, the lines in the rooms it leaves and enters, and a group leader's group after it. `dir` is a direction (`'north'`, `'ne'`, `'up'`, ...) or a list of them, tried in order until one works. Returns `true` and the way it went, or `false` and why not (for a list, the last one's): `'no_exit'`, `'closed'`, `'locked'`, `'special'` (an exit no monster takes: a map change, a hidden, spell, item, toll or remote exit), `'refused'` (the room past it is another area's), `'full'`, `'held'`, `'slowed'`, `'down'`, `'waiting'` (for its group leader), `'stationary'` or `'gone'`. Options:
    - `forced = true` makes it a push: held, slowed, knocked down or waiting for a leader, it goes anyway (knocked down, it stays down), and its group stays behind. What belongs to the exit and the room still holds, and a stationary monster never moves.
    - `quiet = true` leaves out the stock lines, so the script prints its own (`sm.room.tell` reaches the room it went into).
    - `followers = true` or `false` says whether a leader's group follows, in place of the default: they follow a walk, not a push.
    - An Action-tier call, and an error in a Blow hook: hand it to [`sm.after_blow`](#how-scripts-run). Monster moves don't run room hooks yet (no monster move does).
    - The commons pack's `commons.walk` adds `'random'` (every exit, in a random order), `on_done` and the hand-over from a Blow hook.
  - `m:anger(p)`: a wild monster in the player's room turns on them, as one they attacked would: it follows them, unfriendly, and attacks them in the monsters' rounds. False for an owned monster or one in another room. An Action-tier call.
  - `m:set_display_name(name)`: the name a monster is shown by, in the room line, arrivals and departures and combat lines, and matched by `attack`, `cast` and the other targeting commands: `m:set_display_name('Fang')`. `nil` gives back its kind's name. Control characters are dropped, and the name is cut to 29 characters. Returns false for an empty name. The kind's record is unchanged, and any monster can be named, owned or not. An owned monster's name isn't saved: a pack that brings a pet back names it again.
  - `m:set_bonus{ ... }` and `m:bonus()`: a monster's [stat bonus](#stat-bonuses).
  - `m:pin()` and `m:unpin()`: keep a monster in the active-monster cache, so it goes on acting with no player near, a trade caravan say. Returns whether the monster is there. [Below](#staying-active).
- **Rooms**, by map and room number ([design/rooms.md](../design/rooms.md)):
  - `sm.room.players(map, room)`: handles for the players in the room.
  - `sm.room.monsters(map, room)`: handles for the room's **wild** monsters. Pets are their owners', so they're left out.
  - `sm.room.spawn(map, room, { group = n, minlevel = n, maxlevel = n })` spawns a wild monster from the area type `group` (left out: any) and the level band, as a room's own spawn does; `{ monster = n }` names one kind instead. It goes through the game's generator, so the room's `maxmonsters`, its controlling room's area limit and the kind's alive limit still apply, and so does the room's regeneration delay unless `no_delay = true` (as an Arena room spawns). Returns the monster's handle, or nil when nothing was made. A spec with neither `monster` nor a `maxlevel` above 0 is an error. An Action-tier call.
  - `sm.room.cast(map, room, spell, target)`: the room casts spell `spell` on a player or monster in it, as a stock room spell does: the target's resistance, items that negate the spell, the strength rolled between the spell's minimum and maximum, the messages and the effects. Returns false when the target isn't in that room or there's no such spell or room. An Action-tier call.
  - `sm.room.move(map, room, p)` moves the player there as a teleport does: the one they drag is let go, their followers stop following, and they see the room. Returns false when the room or player isn't there, or the move was stopped (a sysop's jail). An Action-tier call, and an error in a `before_enter` or `before_exit` hook: refuse the move there, or move the player from `after_enter`.
  - `sm.room.exits(map, room)`: the room's exits as they are now, by direction name (`north` ... `southwest`, `up`, `down`; `sm.room.directions` lists them in that order). Each is `{ map, room, kind, open, locked }`: where it leads, the exit type's name in lower case with `_` for spaces (`normal`, `door`, `map_change`, `hidden`, ...), whether it's open (false for a shut or locked door, gate or keyed exit) and whether it's locked. A direction with no exit is left out. Exits needn't go both ways.
  - `sm.room.flags(map, room)`: the room's flags by name, each `true` or `false`: `protected` (no fighting there), `patrol`, `owned`, `specalive`, `cleanup`, `entryspell`, `ganghouse`. An empty table for a room that doesn't exist.
  - The way back from one room to another, over `sm.room.exits`, is the commons pack's `commons.walk.way_back(from, to)`.
  - `sm.room.tell(map, room, text, colour, { except = p })`: one line to everyone in a room, as `p:say_room` sends it, for a room the script's player isn't in. `colour` is `p:tell`'s; `except` leaves out a player, or a list of up to two.
  - `sm.room.on(event, filter, fn)` registers a [room hook](#room-hooks).
  - A room the world doesn't have has nobody in it, and nothing spawns, casts or moves there.
- **Records:**
  - `sm.item(n)`: `name`, `type`, `worn`, `weapon_type`, `armour_type`, `mindmg`, `maxdmg`, `speed`, `accuracy`, `ac`, `dr`, `strreq`, `weight`, `limit`, `cost`, and `has_tag(tag)`.
  - `sm.spell(n)`: `name`, `short`, `energy`, `mana`, `diff`, `level`, `type`, `target`, `element`, `damages`.
- **State:**
  - `sm.saved(p)` is a table kept with the character across logoffs. Assigning a key saves it, and nil removes it. Keys are 1-64 characters, with no `:`.
    - **Values:** strings, numbers (an integer stays an integer, a float a float), booleans, and tables of them: lists (`{ 'attack', 'stay' }`, keys 1, 2, 3... with no gaps) and tables with string keys, nested up to 16 deep. At most 64 KiB a value, and 256 KiB of keys and values per pack per character (4 MiB per pack for `sm.saved_world`); a write past a limit is an error and changes nothing. The limits are `[scripts.store]` in [config.md](config.md). Functions, handles (save a player's or monster's id instead), tables with both kinds of key, and tables that contain themselves are refused with an error naming where in the value the problem is.
    - **Reading gives a copy:** `s.pet.hp = 25` changes only the copy. Assign the value back to save it, or use `s:update('pet', function(pet) pet.hp = 25; return pet end)`, which reads, calls the function, saves what it returns, and returns it.
    - `s:keys()` lists the character's keys in order. `update` and `keys` can't be used as keys.
    - **A pack's keys are its own:** in the `armsman` pack, `sm.saved(p).tactic` is kept as `armsman:tactic`, apart from any other pack's `tactic` and from a loose script's. A loose script's keys stay bare. `s:keys()` lists only the calling pack's keys (a loose script's: only bare ones).
    - **Another pack's values** are read with `sm.saved(p, 'armsman')`. They can't be written: a pack that wants others to change its values offers functions to do it.
    - **Moving a loose script into a pack keeps its values.** The first time a pack reads or writes a key it has no value for, and the bare key has one, the pack takes the value over (`tactic` becomes `armsman:tactic`), so characters keep what they chose. A bare key a loose script has written since the start stays with that script.
  - `sm.saved_world()` is the same for values shared by the whole world, such as a world event's progress or a leaderboard: `sm.saved_world().day = 3`. The same values, copies, `update` and `keys` as `sm.saved`, and the same pack keys: a pack's are its own, `sm.saved_world('harvest')` reads another pack's, and they can't be written. They're kept in `script_world_state` (migration `1001`), read at start, and written back through the persistence worker. Writing is an Action-tier call. The design is [design/script-store.md](../design/script-store.md).
  - `sm.session(p)` is a plain table for this login, gone at logoff.
- **Loot:**
  - `sm.loot.table(name, { { 10, item = n }, { 1, item = m, limited = true, otherwise = n }, { 89, nothing = true } })` defines a weighted table.
  - `sm.loot.roll(name)` picks an entry.
  - `sm.loot.give(p, name)` and `sm.loot.drop(m, name)` roll and give or drop the item. A limited item with no copy free falls to `otherwise`.

| Operation | Lowest tier |
|---|---|
| reading fields, `tell`, `say_room`, `carries`, `wearing`, `monsters_here`, `mod`, `knock_down`, `stun`, `counter` | Blow |
| `give`, `drop`, `damage`, `extra_blow`, `set_mod`, writing `sm.saved` | Action |
| `owner`, `pets`, `level_value`, `target`, `bonus` | Blow |
| `set_owner`, `despawn`, `sm.spawn`, `pin`, `unpin`, `attack`, `stop`, `anger`, `walk`, `heal` (a monster's or a player's), `set_display_name`, `set_bonus` | Action |
| `sm.room.players`, `sm.room.monsters`, `sm.room.exits`, `sm.room.flags`, `sm.room.tell`, `sm.tier`, `sm.after_blow` | Blow |
| `sm.room.spawn`, `sm.room.cast`, `sm.room.move` | Action |

### Owned monsters

An owned monster is an ordinary active monster with a character as its owner. It's what a pack builds pets on; the engine has no pet rules of its own. The design is [design/pets.md](../design/pets.md).

- `m:set_owner(p)` gives the monster to `p`, and `m:set_owner(nil)` makes it wild again. Returns whether anything changed.
- `m:owner()` is the owner's handle, or nil. `p:pets()` lists what `p` owns.
- `m:despawn(reason)` takes the monster out of the world with no death: no drops, no experience, no hooks. Players fighting it stop. The reason is a label for the log. Returns whether it was there.
- `sm.spawn{ monster = n, owner = p, hp = 14 }` makes a monster of kind `n`, already owned by `p`, in `p`'s room (or `map = m, room = r`). `hp` is at most the kind's maximum, and the kind's maximum when left out. It arrives silently, so the pack says what it wants. Returns the handle, or nil when the kind, room or player isn't there, or the room has no free monster place.

What owning changes:

| | Wild monster | Owned monster |
|---|---|---|
| Spawn counts | counts toward its kind's `maxalive` and its room's `maxmonsters` | counts toward neither, so the room spawns another wild one. Made wild again, it's counted in the room it's in |
| Items, coins, experience | its own | none: a monster that becomes owned loses them, its limited items going back to the world |
| Killed | drops, experience to the killer, `monster_loot` | nothing: no drops, no experience, no `monster_loot` |
| Moving | wanders, hunts, follows a group leader, through the exits monsters may take | only with its owner: through the exit they took, whatever its kind, or after any other move (a teleport, a room spell, a map change, a summons) at the end of the event |
| Fighting | picks fights | attacks only the wild monster a script set it on ([below](#fighting)) |
| Active-monster cache | comes and goes | pinned ([below](#staying-active)) |
| Stored | its row in `active_monsters` | never: its row is deleted, and rooms are written without it. A restart doesn't bring it back |
| Owner leaves the game | — | despawned, after the `logout` hooks. A pack keeps what it needs in its store and brings the pet back with `sm.spawn` at `login` |

A pet that follows through an exit leaves and arrives with the stock monster lines. One that catches up after another kind of move is announced with "giant rat hurries after Devin." in the room it leaves and "giant rat follows Devin into the room." where it arrives.

#### Fighting

A pet is on its owner's side. The engine never picks a pet's target: the pack does, from the hooks (`owner_attacks`, `owner_attacked`, `pet_attacked`).

- `m:attack(target)` sets a monster on another in its room, and `m:stop()` clears it. Exactly one of the two must be owned: a pet attacks wild monsters, and a script may set a wild monster on a pet. Two wild monsters, two pets of one owner, and two owners' pets can't fight, so a monster that comes to be owned stops fighting monsters, and any set on it stop too. Returns whether it was set. `m:target()` is the monster it's set on, while that's in its room.
- Each combat round, a monster set on another makes a full round of blows on it, as a monster does on a player: its attack slots (normal attacks only), its energy, the `fighter` and `blow` hooks with a monster handle at both ends, damage shields, and a line to the room for each blow.
- **Its own attacks.** The engine doesn't stop a pet attacking players outside its target. Two stock rules can set any monster on a player, and a pack answers both with `monster_may_attack(monster, player, why)`; returning `false` holds the monster back:
  - `"free"`: the free swing a monster may take at a player walking out of the room. A monster held back is skipped, and the next in the room may swing instead.
  - `"watching"`: HIDE, SNEAK, CLOSE and LOCK ask whether a monster in the room would attack the player. One held back doesn't count.

  Without such a hook, a pet with an evil alignment takes the free swing at its own owner.
- **Fighting back.** A wild monster's stock choice of target is made among the players it sees and the pets attacking it, so a pet gets hurt.
- **Kills.** A monster a pet kills is its owner's kill: their experience (shared as usual with players fighting it), the coins shown to them, and `monster_loot(monster, owner, pet)`. A pet that dies leaves nothing: no drops, no experience, no `monster_loot`; `pet_died(pet, killer)` runs instead. Either way, nothing stays set on the dead monster.

#### Players and pets

Players can't harm pets, for now.

- **Attacks, harmful spells, ROB and USE pass over a pet,** as if it weren't there: `attack rat` with a pet rat and a wild one in the room attacks the wild one. When only a pet matches, the player is told "Giant rat is Devin's pet." ("Giant rat is your pet." to its owner).
- **GIVE to a pet** is refused: "Giant rat has no use for that."
- **Area spells** don't reach pets.
- **Helpful spells reach pets.** A spell that doesn't harm (no attack type or attack area, no damaging, draining, poisoning, hindering or cursing ability, no lowered value) may be cast on a pet like on a player: `cast mend rat` heals a pet rat. A Single or Self-or-single heal, which in stock may not be cast on a monster, may be cast on a pet.
- **A monster that becomes owned** ends every player's fight against it.
- A `pet_refuses(player, pet, action)` hook that returns a string replaces any of those lines.

#### Staying active

Only the monsters in the active-monster cache act: `game.buffers.monsbuf` slots ([config.md](config.md)), which monsters come into when something looks them up (a room display, a fight, a spell) and are pushed out of to make room. A **pinned** monster is never pushed out. Owned monsters are pinned from the moment they're owned until they're wild again or gone (`m:set_owner(nil)` unpins, even a monster a script also pinned). `m:pin()` pins any monster. Pins are lost at a restart.

Pinned monsters take slots like any other, so a realm with many pets in play may want a bigger `monsbuf`. When every slot a monster could go in holds a pinned monster, the cache is too small, and a pinned monster is pushed out after all.

An owned monster that can't follow (its owner's room has no free monster place, or its owner isn't in the game) is **left behind**: `pet_left_behind(pet, owner)` hooks run. If one returns `true` and the owner is in the game, the pet stays where it is and tries again once its owner moves somewhere else; otherwise it's despawned.

### Stat bonuses

`m:set_bonus{ hp_pct = 20, damage_pct = 20, accuracy = 4, ac = 2 }` gives one monster a bonus to its stats without changing its kind's record. Each stat has a percentage and a flat amount: `hp_pct` and `hp`, `damage_pct` and `damage`, `accuracy_pct` and `accuracy`, `ac_pct` and `ac`. The percentage applies first, `base * (100 + pct) / 100 + flat`. Missing keys are 0, and the values must be whole numbers.

- **Hit points** change when the bonus is set. The maximum moves, and the current hit points keep their proportion: a rat at 10 of 20 with `hp_pct = 50` is at 15 of 30.
- **Damage, accuracy and armour** apply to every blow the monster strikes or takes. Damage moves both ends of its range, accuracy its attack value, and armour its defence value. Its spells are unchanged.
- **Setting a bonus replaces the last one,** counted from the monster's hit points without a bonus. `m:set_bonus(nil)` (or `{}`) takes it away.
- **A content reload** that changes the kind's maximum hit points keeps the bonus on top of the new maximum.
- `m:bonus()` returns the eight values, all 0 for a monster with no bonus.

Any monster can have a bonus, owned or not. A wild monster's raised hit points are written with it like any change to its hit points, so after a restart it keeps them without the rest of the bonus. Bonuses are lost when the monster leaves the world and at a restart, so a pack keeps a pet's bonus in its own store and sets it again when it brings the pet back.

## Not covered yet

These are gaps in the first version, which was built for the War Mage and the Armsman:

- Blows between players, and a stock hunter's blow on the monster it hunts, don't run the `fighter` and `blow` hooks. A pet's blows, and blows at a pet, do.
- `monster_loot` can add drops but not take away the stock ones.
- An admin world reload re-applies the definitions but not script help topics. TOPICS doesn't list script topics.
- Pets are partly built: owned monsters, following, pinning, fighting and the refusals are in; display names, stat bonuses and the rest of [design/pets.md](../design/pets.md) come next.
