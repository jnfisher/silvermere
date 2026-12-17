# Monsters: what exists today (survey, 2026-12-14)

Groundwork for `sm.define.monster` and spawn control. Sources: `crates/silvermere-types/src/records/monster.rs`,
`docs/scripting.md`, `crates/silvermere-engine/src/monsters/*`.

## 1. A monster kind (`KnownMonster`, the 732-byte `monster` record)

| Field | Meaning |
|---|---|
| `number` | known-monster number (key) |
| `name` | name (up to 30) |
| `montype` | generation type: 0 Lair, 1 Wanderer, 2 NPC, 3 Living, 4 Random, 5 Guard, 6-35 Group 1-30, 36 Arena, 37 Angel, 38 Quest. What a room's `mongroup` matches |
| `level` | level; experience awarded is `exp * level` |
| `genindex` | generation index: what a room's `minlevel`/`maxlevel` filter |
| `exp` | experience |
| `maxhp`, `hpregen` | hit points; hit points healed per slow tick |
| `energy` | energy per round (pays for attacks) |
| `ac`, `dr`, `magicres`, `bsdefense` | armour class, damage resistance, magic resistance, backstab defence |
| `charmlvl`, `charmres` | player level needed to charm; resistance to enslaving |
| `alignment`, `gender`, `undead` | alignment; It/He/She; affected by "Kill Dead" |
| `followpct` | % chance to follow (chase) a player |
| `group`, `grouprole`, `maxfollow` | group number; Solo / Leader / Follower / Stationary; members a leader takes |
| `maxalive`, `curalive` | how many may be alive (0 = no limit); alive now |
| `regenhrs`, `killed_at` | unique (maxalive 1) wait after a kill, hours; when last killed |
| `wornitem`, `weapon` | item worn (for its abilities only); weapon item |
| `abilities[10]` | ability number + value pairs |
| `attacks[5]` | per slot: `kind` (None/Normal/Spell/Rob), `accuracy` (spell number for Spell), `pct` (cumulative chance), `min`/`max` damage (cast % / cast level for Spell), `energy`, `hitspell` (cast on a hit), `hitmsg`/`defmsg`/`missmsg` |
| `spells[5]` | spells cast after combat rounds: `spell`, `pct` (cumulative), `level` |
| `createspell`, `deathspell` | cast when generated; cast when killed |
| `items[10]` | carried items: `item`, `uses`, `pct` chance carried (drops) |
| `cash` | most coins carried (runic, plat, gold, silver, copper) |
| `arrivemsg`, `deathmsg` | message numbers for arrival and death |
| `talktext`, `randtext` | text blocks for ASK and random room events |
| `namelist` | random-name list (`get_random_name`) |
| `desc[4]` | description, 4 lines |

Message and text-block numbers point at records that a pack can already define (`sm.define.message`).

## 2. A live monster (`ActiveMonster`, 386-byte `actmon`)

Copied from the kind at spawn: `level`, `maxhp`, `alignment`, `followpct`, `dr`, `ac`, `exp`, `maxenergy`, `hpregen`,
`montype`, `grouprole`, `wornitem`, `weapon`, `items` + uses, `cash`, `name` (random name if a namelist).
Its own state: `number`, `knownnum`, `map`/`room`, `genroom`, `hp`, `energy`, `poison`, `following`, `friendly`,
`target`, `trail[]`, `hunters[10]`/`hunting`, `inactive`, `flags`, `lastdir`, `lastupd`, `spells[5]` (spell, value,
rounds), `downrounds`, `created`.

## 3. How monsters live in the world

| Stage | Where | What happens |
|---|---|---|
| Spawn pass, every 5 s | `spawn_pass.rs` | rooms with players: Normal 5%, Arena 90% if players outnumber monsters. Pool = kinds of the room's `mongroup` in its `genindex` band, or the room's `genmonster` |
| Room entry | `movement/move_user.rs` | `specmon` remade if dead (no delay); a Lair with no other player refills up to `maxmonsters` |
| Start-up | `preload_cycle` | specific monsters, lair and shop fills |
| Generate | `generate.rs` | refusals: empty pool, room full, no slot, regen delay, area cap (`ctlroom`/`areamax`), `maxalive`, unique `regenhrs` wait. Then the record, `createspell`, arrival line |
| Active cache | `cache.rs` | only `game.buffers.monsbuf` monsters act; `m:pin()` keeps one in |
| Fast cycle | `following.rs` | get up, follow a player, give up following |
| Medium cycle | `following.rs`, `move_monster.rs` | wander (by `grouprole`; leaders take followers), hunters track trails |
| Slow cycle | | `hpregen`, poison, lasting spells tick down |
| Combat round, 5 s | `combat_ai.rs` | per player in a room, each monster: script target (`m:attack`) > follower rules > hunter step > `monster_ai::choose` (50 + draw - 5 x attackers per visible player). Attack slot by `pct`: Normal blow, Spell cast, Rob. Then `spells[]` casts |
| Free attack | `move_user.rs` | monsters get a swing at a player walking in/out |
| Death | `combat/kill_monster.rs` | exp split, room counts (`lastkill`, `specalive`, area count), `deathspell`, `deathmsg`, items/cash drop, `monster_loot` |

## 4. Hooks that reach monsters today

### Global (`sm.on`)

| Hook | Receives | Returns |
|---|---|---|
| `fighter` | attacker, defender (either may be a monster), `a`, `d` tables (`av`, `dv`, `defalign`, `dr`, `energy`, `mindmg`, `maxdmg`, `dodge`, `crit`, `defmod`, `hit_pct`, `fast_bonus`), move | edit `a`/`d` in place |
| `blow` | attacker, defender, `b` (`outcome`, `damage`, `critical`), move | set `b.damage` |
| `hit_roll`, `crit_roll`, `damage_roll`, `dodge_roll` | attacker, defender, `r` | edit `r` in place |
| `struck` | player, monster, `b` (`damage`, `critical`), move | nothing (after a landed player blow that left it alive) |
| `monster_choice` | monster, player | number added to the odds of attacking that player |
| `monster_may_attack` | monster, player, `"free"` or `"watching"` | `false` holds it back |
| `counter` | player, monster, outcome, damage, killed | nothing |
| `cast` / `cast_done` | player, target (may be a monster), spell, `c` / `r` | edit `c` or `false` / nothing |
| `swing` | player, monster, blow number | `false` ends the round |
| `monster_loot` | monster, killer or nil, pet or nil | nothing (add drops with `m:drop`) |
| `pet_died`, `pet_attacked`, `pet_left_behind`, `pet_refuses`, `owner_attacks`, `owner_attacked`, `owner_died` | owned-monster events | see `docs/scripting.md` |
| `round_tick` | nothing | nothing |

### Room hooks (`sm.room.on`, filter by map/rooms/`who = 'monster'`)

`before_enter`/`before_exit` (forced arrivals can't be refused), `after_enter`, `after_exit`, `tick`: each gets `ctx`
(`room`, `from`, `forced`) and the arriving player or monster.

### What a script can do to a monster (`sm.monster(id)`)

Reads `name`, `kind_name`, `number`, `level`, `hp`, `maxhp`, `ac`, `dr`, `map`, `room`, `down`, `pinned`, `hpregen`,
`regenhrs`, `charm_level`. Calls: `damage`, `heal`, `knock_down`, `stun`, `add_spell`, `resist`, `drop`, `walk`, `anger`,
`attack`/`stop`/`target`, `set_owner`/`owner`/`despawn`, `set_display_name`, `set_bonus`/`bonus`, `pin`/`unpin`,
`level_value`. Spawning: `sm.room.spawn(map, room, { monster | group, minlevel, maxlevel, no_delay })`, `sm.spawn`.

## 5. Gaps

**Definitions**
1. No `sm.define.monster` (new kinds) or `{ change = n }` (edit a stock kind's fields, e.g. `montype`). Biggest gap.
2. A room's spawn list: rooms can only name one `genmonster` or one `montype` group.
3. `specmon` ignores `regendelay` and records no kill time: no delay for a room's own monster.

**Spawning and death**
4. Spawn hooks, both sides of `generate` (Jeff, 2026-12-14: required). `before_spawn`: the room, the reason
   (pass / lair / specmon / preload / script) and the chosen kind; may change the kind or refuse, and may set the name (skipping `get_random_name`; the arrival line uses it) or
   pass a table of name parts for a script-side namer. `after_spawn`: the new
   active monster and its room; may edit its live data (name, hp, stats, items, cash, spells). Built so far (#79): `before_spawn` as a room hook (`sm.room.on`), with `ctx.reason`, `ctx.monster` and the arrival line (`ctx.arrive`). Changing the kind, refusing, the name and `after_spawn` are still to come.
4a. Traits (Jeff, 2026-12-14): a name part with stat mods, chosen in `before_spawn`, applied in `after_spawn`
   ("fat": less energy, slower, more hp; "vicious": worse AC, harder hits). Build on `m:set_bonus`; check its eight
   values cover energy, accuracy and damage, and add what's missing. Likely a `traits` library pack.
4b. Stealth monsters: monsters can't hide, sneak or backstab today (no hidden flag on `actmon`; the stealth code in
   `monsters/` is about players). Needs: a hidden state (`s.hidden` in `before_spawn`, `m:hide()`), left out of the room
   list and targeting until found (search, See Hidden), a monster backstab at players and at monsters it's hostile to,
   revealing on the attack, and hooks for each.
5. `spawn_pick` / pool hook: change which kind the spawn pass, lair fill or `specmon` makes, or refuse it.
6. `monster_died`: fires only for pets (`pet_died`); `monster_loot` is the only wild-death hook. No hook for exp award, death message or `deathspell`.
7. `monster_loot` can't remove stock drops (already listed in "Not covered yet").
8. `monster_despawned` / leaving the cache.

**Behaviour**
9. `monster_round`: before a monster's turn in the combat round, to replace or skip it (choose a slot, cast, flee). Today only `monster_choice` (target odds) and `monster_may_attack` (veto).
10. `monster_attack_pick`: which of the 5 attack slots, or a scripted attack. Monster blows do run `fighter`/`blow`/rolls.
11. `monster_cast`: the `spells[]` after-round casts, `hitspell`, `createspell`, `deathspell`: no hook to change or cancel.
12. `monster_rob`: Rob attacks have no hook.
13. `monster_moves`: wandering, following, hunting and group moves. `before_enter` with `who='monster'` can refuse a walk into a room, but there is no hook to pick the direction, stop a chase (`followpct`) or give up following.
13a. Groups (needed for the Dragon Teeth Hills war module): a `group_follow` hook (leader, member, direction,
    returns whether it follows, run in `take_followers`); a `group_wait` hook (member, leader, whether it waits);
    script-made groups that don't depend on the kind's `group`/`grouprole`/`maxfollow` (`m:set_leader(l)`, `m:leader()`,
    `m:followers()`); group spawns ("a chieftain with 2-4 grunts"). Also: wild monsters fighting wild monsters
    (`m:attack` today needs exactly one side owned), i.e. factions/sides, plus pinning so armies act with no player near.
14. `monster_struck` for monster defenders on blows by other monsters, and `struck` for spell damage. `struck` is player blows only.
15. Free attacks on room entry/exit: only `monster_may_attack "free"` can veto, not change.
16. Regeneration: no hook on the slow-tick `hpregen`/poison.
17. Talk: `ASK` (`talktext`) and `randtext` room events have no hook.
18. Handle gaps: no reads for `exp`, `alignment`, `montype`, `group`/`grouprole`, `items`, `cash`, `energy`, `following`, `spells`; no `m:set_hp`, `m:give(item)`, `m:set_cash`, `m:say`.

## 6. Finding: stock monsters share message records, and some texts are never shown (2026-12-15)

A message record (WCCMSG) always holds three texts, laid out for spells: to the actor, to
the target, to the room. A monster's uses of messages each read only some of them:

| Use | Text 1 | Text 2 | Text 3 |
|---|---|---|---|
| attack `hitmsg` | hit, to the player | hit, to the room | not read |
| attack `defmsg` | no damage, to the player | no damage, to the room | dodge, to the player |
| attack `missmsg` | dodge, to the room | miss, to the player | miss, to the room |
| `arrivemsg` | spawn arrival, to the room | not read | not read |
| `deathmsg` | not read | not read | death, to the room |

**The stock data packs several uses into one record.** The giant rat's message 27 is both its
`hitmsg` (texts 1-2: "The %s bites you for %d damage!") and its `deathmsg` (text 3: "The giant
rat falls to the ground with a tortured squeak."). That's why the death line is text 3. In the
stock database, 527 of the 617 death messages also carry hit texts in slots 1-2.

**Two arrival texts are authored but never shown.** The arrival record's texts 2 and 3 hold a
leaving line and a following-you-in line. For the giant rat's message 26:

| Text | Giant rat's text | Read? |
|---|---|---|
| 1 | "A %s creeps into the room from %s." | yes, when it spawns |
| 2 | "The %s creeps out of the room to %s." | no |
| 3 | "The giant rat creeps in after you!" | no |

A monster walking between rooms gets the built-in lines (`MonsterLeftDir`,
`MonsterArrivesDir`, in `monsters/move_monster.rs`), so only the spawn line reads `arrivemsg`.
305 of the 336 stock arrival messages have a leaving line and 236 a follow line, all unshown.
The rebuild follows the original's code, so they are probably unused in MajorMUD too. This
hasn't been checked against the original itself.

**Not planned.** Showing them would be a behaviour change: per the project rule, an engine hook
plus Lua in a pack, with the stock lines left as the default. It is noted here in case it's
wanted later.

**Empty texts aren't skipped.** A text that is read but empty goes out as a blank line: the
templates are `{text}\r`. The arrival is the exception, with its own blank form. So a pack's
message must fill every text its use reads.

## 7. Deferred idea: monster lines without hand-built messages (2026-12-15)

**Status:** parked. Jeff will write some monsters with the three-text messages as they are, to
see the shape of the data, before deciding. The docs explain each text in the meantime.

**The problem.** A pack writing a monster's lines has to build three-text messages and leave
the unread texts as `''`. Which texts are read depends on the use (section 6), and `defmsg` and
`missmsg` split a dodge between them. Read texts can't default to `''`, because an empty read
text goes out as a blank line.

**The proposal.** Monster fields take the words, and the definitions code builds the hidden
messages:

```lua
sm.define.monster{ id = 'orc_thief', ...,
  arrivemsg = '%s slinks in from %s, one hand on a dagger.',    -- one string, put in text 1
  deathmsg  = 'The orc thief crumples.',                        -- one string, put in text 3
  attacks = {
    { pct = 80, ..., verb = 'stabs' },                          -- one word: all 8 lines
    { pct = 20, ..., verb = 'kicks', hit = 'kicks you in the shin for %d damage!' },
  } }
```

- **`arrivemsg`, `deathmsg` as strings:** each fills the one text its use reads. The unread ones
  are left empty.
- **`verb`:** writes the hit, no-damage, dodge and miss lines, each to the player and to the room,
  in the game's own built-in pattern ("Orc thief stabs you for 4 damage!", "Orc thief stabs at
  you and misses."). No read text is left empty, and a weaponless monster needs only this.
- **Overrides,** each optional, one line each: `hit`, `armour`, `dodge`, `miss` (to the
  player), `room_hit` and the others (to the room), and `miss_verb` where "<verb> at" reads
  badly.
- **Numbers keep working:** `hitmsg = sm.id.message(...)` and the rest stay, for stock messages
  and full control.
- **Stable numbers:** the hidden messages are named in `ids.lock` (`orc_thief.attack1`), so they
  keep their numbers.

**To decide when it's picked up:** whether `verb` covers real monsters well, judged from the
ones written by then; the override names; and whether the stock pattern of one record shared by
hit and death (section 6) should be offered too.

