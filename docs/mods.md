# Mods: Nightmare Redux mod packs

Sysops have shared changes to the world for years as small Microsoft Access databases
(`.mdb`) exported by Nightmare Redux (NMR), the Windows editor for MajorMUD's data files: a new
spell set, a quest, a shop, a reworked area. The mudinfo.net forums hold well over a hundred.
In NMR a sysop imports one over their data files with the server stopped. silvermere applies
one to the running game, from the [console](web.md#the-console), the command line or the
[admin API](admin-api.md#v1mods-mod-packs), and nobody is disconnected:

```sh
silvermere mod show SpellMod_v2.1.zip               # what it holds, and its readme
silvermere mod apply SpellMod_v2.1.zip --dry-run    # every record it would add or change
silvermere mod apply SpellMod_v2.1.zip              # back up, apply, reload; or roll back
silvermere mod list                                 # what has been applied
silvermere mod undo 20261204-031245-spellmod-v2-1   # put it all back
```

## What a mod is

A mod pack is an ordinary NMR export holding only some records: the `Items`, `Rooms`,
`Spells`, `Monsters`, `Shops`, `Classes`, `Races`, `Messages`, `TextBlocks` and `Actions`
tables, with the rows the mod adds or changes, and an `Info` table naming the NMR version and
the data files it came from. NMR's import writes each row over the record with the same key
("Existing Records: Update") or adds it, and silvermere does the same: a row's columns
replace those members of the record, every other member stays as the world has it, and a key
the world lacks becomes a new record. A text block number in the pack replaces every part of
that block.

What it takes:

- an `.mdb`;
- a `.zip` as the mod was posted: its `.mdb` files are applied one after the other in name
  order, and its readme (`.txt`, `.nfo`, `.htm`) is kept with the report. Files with `undo` in
  the name (Lair Mod's `_Undo_ALL.mdb`, Spell Mod's `SpellMod_v1.0_Undo.mdb`) put back what the
  others change, so they are left out unless named with `--file`;
- a folder holding `.mdb` files, read the same way.

A `.rar` is refused with a note to unpack it first (7-Zip, `unar`). Mods that come as a DLL
for the original server (engine add-ons) are code, not data, and cannot be applied.

## What an apply does

On a running server an apply or an undo reserves the world for the whole operation below:
an editor's [`/v1/world-hold`](admin-api.md#v1world-hold-publishing-into-the-running-game)
is refused with `409 held` until it finishes, and an active editor hold refuses the mod
with `409 held`. The game's own writes are still held only from step 4.

1. **read** the pack and its files;
2. **plan**: read the world's content from the database and work the pack out over it, field
   by field. Nothing is written if every record is already as the pack has it ("changes
   nothing: the world has it already");
3. **backup**: a backup as [`silvermere backup`](cli.md#silvermere-backup) takes one, into the
   backups folder (the console's **Backups** panel lists it);
4. **hold**: on a running server, the game's own writes (saves, kills, floors) wait while the
   world tables change, as [`/v1/world-hold`](admin-api.md#v1world-hold-publishing-into-the-running-game)
   holds them for an editor;
5. **write** every record in one transaction: a failure writes nothing;
6. **reload**: the running game takes the new world between two commands, as
   [`/v1/reload-world`](admin-api.md#post-v1reload-world) does. A stopped server reads it at
   its next start.

If the game refuses the new world (its checks fail, say a special room is missing), the
apply is **rolled back**: the records the pack replaced are written back, the records it added
are removed, and the game reloads the world as it was. The report says so, with the reason,
and the backup from step 3 is still there. If putting the old records back fails too, the
report's status is `rollback_failed`, not `failed` or `rolled_back`, and its error names the
backup to restore; the world may still hold the pack's changes.

The live parts of the records stay as play left them: what lies on a room's floor, a shop's
stock, a limited item's copies in play, a known monster's alive count and its last kill. A
monster's `Active`, `Date Killed` and `Time Killed` columns are not taken, as in a
[realm import](import.md#nightmare-redux-databases).

### The report

Every apply leaves a report: each step and whether it worked, the counts per table (added,
updated, unchanged, skipped), the warnings, and every record it changed with the fields it
changed, before and after:

```
SpellMod_v2.1.zip: applied
id 20261204-032008-spellmod-v2-1
pack SpellMod_v2.1.mdb (Nightmare Redux v1.8.1, data files v1.11p, 8/8/2021)
  ok   read: 1 pack(s): SpellMod_v2.1.mdb
  ok   plan: 43 to add, 283 to change
  ok   backup: ./data/backups/silvermere-20261204-032008.db
  ok   hold: the game's writes are held
  ok   write: one transaction
  ok   reload: the game took the new world (2944 ms)
items: 0 added, 1 updated, 0 unchanged, 0 skipped
spells: 43 added, 172 updated, 47 unchanged, 0 skipped
actions: 0 added, 0 updated, 64 unchanged, 0 skipped
monsters: 0 added, 110 updated, 0 unchanged, 0 skipped
  updated items 121 (scroll of protective aura): 1 field(s)
  updated spells 1056 (dark binding): 32 field(s)
  ...
```

`--fields` lists each field (`mana: 60 -> 30`). Read the preview before applying: a pack exported
from a whole set of data files rather than built for sharing may carry values for fields the
mod never meant to change, and the preview is where that shows.

## Choosing what goes in

| Option | Console | Effect |
|---|---|---|
| `--skip-existing` | Records it already has: **keep ours** | add only the records the world lacks; leave the rest alone (NMR's "Existing Records: Skip") |
| `--only spells,items` | **Only** | only these tables (`rooms`, `items`, `monsters`, `spells`, `classes`, `races`, `shops`, `messages`, `text_blocks`, `actions`) |
| `--file NAME` | the file list under a preview | only these files of a zip or folder, in name order; names an undo file to apply it |
| `--no-backup` | (always backs up) | no backup first; for a stopped server only |

## Running or stopped

`silvermere mod apply` and `undo` find out whether a server is running on the database. If one
is, they send the pack to it through the admin API and the server does the work, which needs
an `admin` token (`SILVERMERE_ADMIN_TOKEN`, or one in `silvermere.toml`;
[admin-api.md](admin-api.md#tokens)); a folder is zipped for the trip. If none is, they write
the database themselves, and the server takes the world at its next start. `show`, `--dry-run`,
`list` and `report` only read.

On the console, **Mods** has the same: choose the file, **Preview**, read what it would
change, **Apply…**. An apply or an undo asks for your password again unless you gave it in
the last 10 minutes, as other actions that change the game do. **Undo…** on a mod's report
puts it back.

## History and undo

Each mod applied is kept in `<data_dir>/mods/<id>/`:

| File | Holds |
|---|---|
| `record.json` | the report |
| `undo.json` | the records it replaced, as they were, and the keys of those it added |
| `apply.json` | what it wrote |
| the file as given | the pack itself |

so the history and the undo survive restarts and upgrades. `silvermere mod list` and the
console list them, newest first; a mod that failed, was rolled back or whose rollback failed
is listed too, with why. If `record.json` cannot be saved after a committed apply or undo, the
command reports `record_save_failed` with the record's committed status (`applied` or
`undone`) and the path, so the changed world is not hidden.

`silvermere mod undo ID` (or **Undo…** on the console) takes a backup, writes back the records
the mod replaced, removes the ones it added, and reloads, with the same hold and rollback as an
apply. A mod applied later that changed some of the same records would lose those changes, so
the undo is refused (`409 later_mods`, naming the mod and the records) until those are undone
first, or `--force` says to go ahead. A mod is undone once.

Mods that change the same record overwrite each other: the one applied last wins, as in NMR.
The preview shows which of a pack's records are already changed.

## Checked

Every `.mdb` posted in the mudinfo.net mod forums (234 files, collected 2026-12-03)
plans, applies over the stock world, and undoes back to exactly the stock world. MudRev's whole
database applied as a mod gives the same world as importing it as a realm. CI keeps three of
the posted mods as fixtures (`crates/silvermere-import/tests/fixtures/mods/`): Spell Mod v2.1
(172 spells rebalanced, and 43 monster copies of them that 110 monsters now cast), 5th
Weapon Trader (a new NPC with his room, items and text) and Repent System v1.0 (stock rooms edited with play on their floors).
