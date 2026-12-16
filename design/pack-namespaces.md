# Pack namespaces: packs named by where they come from

Status: design, for review. Nothing here is built yet.

## Why

A pack is known by its bare name: `armsman`. That name is the pack's identity everywhere:

- its folder, `scripts/packs/armsman/`;
- its record names in `ids.lock` (`item armsman:knife = 9301`);
- its saved values in the database (`armsman:tactic` in `script_state` and `script_world_state`);
- `sm.settings('armsman')`, `sm.saved(p, 'armsman')` and another pack's `armsman:knife`;
- `depends`, `packs.lock`, and the `scripts update` and `scripts remove` commands.

Two authors can each write an `armsman`. Today the second can't be installed beside the first, and if a sysop swaps one for the other, the new pack inherits the old one's record numbers and saved values. Moving folders alone doesn't fix this, because every item in the list above still uses the bare name.

This design gives each pack an **id** made from its **origin**, the repository that publishes it, and its name, and uses that id everywhere the bare name is used now.

## The manifest

Two fields become required in `pack.toml`:

```toml
name = "armsman"
version = "0.5.0"
description = "The Armsman: tactics and maneuvers"
requires = ">=1"
origin = "github.com/jyurkiw/silvermere-modules"   # the repository that publishes the pack
type = "classes"                                    # its category
depends = [
  { name = "armsman_weapons", source = "jyurkiw/silvermere-modules:items/armsman_weapons" },
]

[settings]
class_name = "Armsman"
```

- **`origin`** is the publishing repository as `host/path`, with no scheme, no `.git` and no trailing `/`. The host may carry a port (`pi.lan:3000/jeff/mods`). The path may have more than two parts on GitLab (`gitlab.com/group/sub/mods`). Origins are compared and stored lower-case. A Bitbucket author writes `bitbucket.org/them/their-mods`.
- **`type`** is one of the registry categories, spelled as the registry folders are: `abilities`, `classes`, `items`, `monsters`, `quests`, `races`, `systems`, `tools`, `zones`. It decides where the pack is installed. It has no other effect: a `classes` pack may define items too.
- **`install` refuses a pack without both fields**, and names the missing one. `scripts check` reports the same thing for a pack copied in by hand.

## The id

A pack's **id** is its origin and its name: `github.com/jyurkiw/silvermere-modules/armsman`.

- **A name is unique within its origin.** The type isn't part of the id, so one repository can't publish `classes/armsman` and `items/armsman`. `install` refuses the second, and `scripts search` flags a registry that has both.
- **Record names** in `ids.lock` become `<id>:<name>`:
  ```text
  item github.com/jyurkiw/silvermere-modules/armsman_weapons:mjolnir = 9300
  ```
  An id never contains `:` except in a host's port, and a record name never contains `:` or `/`, so the last `:` splits the id from the name.
- **Saved values** are stored as `<id>:<key>` in the same way.
- **`packs.lock`** is keyed by id, and keeps the source each pack was installed from, as it does now.
- **Loose scripts are unaffected.** Their names and keys stay bare.

## The folders

Packs are installed at `scripts/packs/<host>/<path>/<type>/<name>/`:

```text
scripts/packs/
  github.com/jyurkiw/silvermere-modules/
    classes/armsman/pack.toml
    items/armsman_weapons/pack.toml
  pi.lan+3000/jeff/mods/
    races/gnome/pack.toml
```

- **A port is written `+port` in the folder name**, because Windows doesn't allow `:` in a path. `+` can't appear in a host name, so this is never ambiguous. The id keeps the `:`.
- **The loader finds packs by their manifests**, not by depth. Any `pack.toml` under `packs/` is a pack. Its folder must match its `origin`, `type` and `name`, or `scripts check` names the mismatch. A pack folder can't hold another pack.
- **A script's pack** is the pack whose folder holds the file. This is how `sm.id`, `sm.saved` and `sm.settings` know who is calling. Today that's the first folder under `packs/`; it becomes the nearest folder above the file that has a `pack.toml`.

## Naming another pack in Lua

Scripts keep using short names. Without this, every pack that names another one would need editing.

- **Inside a pack**, nothing changes. `sm.id.item('knife')` in the Armsman is that pack's `knife`.
- **Another pack's records, settings and saved values** can be named by its short name: `sm.id.item('armsman_weapons:mjolnir')`, `sm.settings('armsman_weapons')`. A short name is looked up in this order:
  1. a pack with the same origin as the calling pack;
  2. the one installed pack with that name, from any origin.

  If neither finds exactly one pack, the call fails and the error names every id that matched. The full id always works: `sm.id.item('github.com/jyurkiw/silvermere-modules/armsman_weapons:mjolnir')`.
- **The lookup is done at load time where it can be**, so `scripts check` catches an ambiguous name before the server starts.
- **`depends`** is resolved the same way: same origin first, then the only installed pack with that name. A dependency may also be written as a full id.

Packs from one repository usually name each other, and the same-origin rule keeps those references working even after another repository adds a pack with the same name.

## The whole manifest in Lua: `sm.pack()`

The loader already reads every `pack.toml` into memory before any script runs. That's how `sm.settings()` gets `[settings]` today. `sm.pack()` returns the calling pack's whole manifest as a Lua table, and `sm.pack('armsman_weapons')` returns another pack's. Lua gets no new file access.

- **It's a function, not a global table.** Every pack's scripts share one Lua state, so a plain `sm.pack` table couldn't know which pack is reading it. `sm.pack()` works out its caller the same way `sm.settings()` does.
- **Each call returns a fresh copy**, so a script can't change what another script reads.
- **It holds every field**, including fields silvermere doesn't use. That gives authors a place for fixed facts about the pack, under a table of their own:
  ```toml
  [class]
  title = "Armsman"
  ```
  The table also carries the pack's `id`, worked out by the loader.
- **`sm.settings()` stays**, and still returns `[settings]` (with the sysop's changes, below).

### What goes where

- **Fixed facts** that a sysop has no reason to change go in the author's own tables (`[class]` above).
- **Anything a sysop may need to change**, including a class's in-game name, goes in `[settings]`. Two class packs from different authors can both call their class "Armsman". Ids keep their records apart, but players would see two classes with the same name, so the sysop renames one.

### Sysop changes that survive an update

Today a sysop changes a setting by editing the pack's `pack.toml`, and `scripts update` replaces that edit. Changes move to a file of their own, `scripts/settings.toml`, keyed by id:

```toml
["github.com/someone/mods/armsman".settings]
class_name = "Man-at-Arms"
```

`sm.settings()` returns the pack's `[settings]` with these values laid over it. `scripts update` doesn't touch the file. A key the new version no longer has is reported by `scripts check`.

## The commands

- **`scripts install`** reads `origin` and `type` from the manifest and installs the pack in its folder.
  - **An id that's already installed** is refused, as now, unless the source is the same (that's `scripts update`).
  - **A source that differs from the origin** is allowed: a mirror, a fork, or a local Gitea copy keeps the origin's identity, so its records and saved values are shared with the original's. `install` says so, naming both, so a sysop who didn't expect that can stop. `packs.lock` keeps the real source, and `update` fetches from it.
- **`scripts update`, `remove` and `list`** take a short name when only one installed pack has it, and the full id otherwise. The error for an ambiguous name lists the ids.
- **`scripts search`** shows each pack's id. It flags a pack whose `origin` isn't the registry it was found in (a mirror registry, or a mistake), a pack missing `origin` or `type`, and a pack whose `type` doesn't match its category folder.
- **`scripts remove`** finds a pack's records in `ids.lock` by its id prefix, as it does now with the bare name.

## Upgrading an existing server

A server with packs in the old layout needs one upgrade. Record numbers don't change, so characters, items, the world and the database's own records are untouched. Only names and keys are renamed. No database needs to be rebuilt.

A new command does it: `silvermere scripts upgrade-packs`. The server must be stopped: the command takes the store's single-writer guard, so it refuses while a server runs on the store, as the `character` commands do.

1. **Read the old packs.** For each `scripts/packs/<name>/pack.toml`, take `origin` and `type` from the manifest. For a pack whose manifest has no `origin`, use the repository it was installed from, from `packs.lock`, and say so. A pack with neither, or with no `type`, stops the upgrade before anything changes, and the message names each one.
2. **Back up.** Write `ids.lock.bak` and `packs.lock.bak`, and say that the database should be backed up first (`silvermere backup`).
3. **Rename the saved values** in `script_state` and `script_world_state`, `<name>:<key>` to `<id>:<key>`, in one transaction.
4. **Rewrite `ids.lock` and `packs.lock`** with the ids.
5. **Move each pack folder** to its new place.

Each step checks what's already done, so a run that stopped part-way can be run again. Until the upgrade is done, the server and `scripts check` refuse an old-layout `packs/` folder and name the command to run. They don't upgrade by themselves, because the upgrade renames rows in the database.

## Order of work

1. **The manifest and the loader** (`silvermere-script`): `origin` and `type`, finding packs by manifest, the id, `<id>:<name>` in `ids.lock`, short-name lookup, `sm.pack()`.
2. **Saved values** (engine and database): keys by id, the same short-name lookup for `sm.saved(p, pack)`.
3. **`scripts/settings.toml`** and the merged `sm.settings()`.
4. **The commands**: `install`, `update`, `remove`, `list` and `search` by id.
5. **`scripts upgrade-packs`.**
6. **silvermere-modules**: `type` in every `pack.toml`, the Armsman's class name in `[settings]`, and a release.

## Open questions

- **`type` values:** plural, to match the registry folders (`classes`), as above, or singular (`class`), with the folder spelling worked out from it?
- **A name clash inside one origin** is refused. Should the type become part of the id instead, so one repository can publish `classes/armsman` and `items/armsman`?
