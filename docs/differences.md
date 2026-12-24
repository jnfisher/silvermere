# How silvermere differs from the original

silvermere plays like MajorMUD 1.11p as players and MegaMud saw it. The rules follow the
original 1.11p. This page lists what is different. Anything not listed is meant to be the same.

- [Deleted](#deleted)
- [Product decisions](#product-decisions)
- [Changed on purpose](#changed-on-purpose)
- [MajorMUD Plus](#majormud-plus)
- [Kept exact](#kept-exact)
- [Not the same numbers](#not-the-same-numbers)
- [Sysop commands and menu (T-055)](#sysop-commands-and-menu-t-055)

## Deleted

No replacement and no option. Each one is a validation, a host feature or a piece of the old host.

- Registration checks and the registration whitelist.
- Activation codes and add-on codes.
- Demo mode and the `DEMOLVL` option ([config-defaults.md](config-defaults.md)).
- Player-limit gating tied to a licence level.
- The `WCCDMA.SYS` IP whitelist.
- BBS credits and every "not enough credits" path.
- The Worldgroup client/server agent.
- Split-screen mode and the emulation test mode.
- The vacation stub.
- The mail hooks.
- `WCCRECOV.FLG` crash recovery. The server saves through a persistence worker instead.
- BBS pages from other modules.
- The host commands `/P`, `/#` and `/SYS`, and all other host global commands. Who is online,
  broadcast and sysop actions are `silvermere sysop` and the [admin API](admin-api.md).
- The second line of the "game full" message, which asked the sysop to upgrade a licence.

## Product decisions

Stated here so they are not read as differences from a stock install.

- **Death at -200.** `game.death_hp = -200`, the value the distribution shipped (the compiled-in
  default was -10).
- **One character per account.** Fixed; there is no setting for it ([auth.md](auth.md)).
- **Open signup** and a **3600 second inactive timeout** are under Changed on purpose below.

## Changed on purpose

- **GMCP.** Telnet clients are offered GMCP (`net.gmcp`): room data for Mudlet's mapper and
  health, mana and status for its gauges. A client that agrees also gets the direction names
  without their hidden anti-script letter, which it would otherwise show, since such clients
  apply no backspaces. Mudlet and other scrolling-log clients, named by their GMCP
  `Core.Hello`, also get the line-mode stat editor instead of the full-screen form, which they
  cannot draw; a GMCP client that is an ANSI terminal too (MudPlay) keeps the form. MegaMud and plain telnet decline GMCP and see the original text. See
  [net.md](net.md#gmcp) and [clients.md](clients.md#mudlet).
- **Character set negotiation.** Telnet clients are told the text is CP437 (telnet CHARSET,
  `net.charset_negotiation`), so Mudlet switches its encoding by itself. Clients that
  refuse or ignore the offer get the same bytes as before. See [net.md](net.md#charset).
- **Every shop restocks.** The original queued restocks only for shops 0-199 and each restock
  pass looked at only the 1000 newest queue entries, so a world with more shops never restocked
  the rest, and once the queue passed 1000 entries the older ones stayed empty for ever.
  silvermere walks every shop and the whole queue; a world under both sizes, the stock one
  included, restocks exactly as before. `SYSOP LIST RESTOCK [shop]` filters by shop before its
  2000-line cap and its `Total I2R` counts every pending entry, so a shop whose entries are old
  is listed and a long queue is counted in full ([shops.md](engine/shops.md#restocking)).
- **Accounts.** Passwords are stored with argon2id, failed logins lock an account for a while, and
  passwords are 1-128 bytes with no 5-9 character limit. See [auth.md](auth.md),
  [lockout code](../crates/silvermere-auth/src/lockout.rs).
- **Empty login input.** A blank or whitespace-only line at `Username:` or `Password:` asks the same
  prompt again and is not a failed attempt, so a stray Enter from a login script is harmless
  ([login code](../crates/silvermere-auth/src/login.rs)). Whitespace-only passwords are refused at
  signup and `account set-password`.
- **A second login can take the account over.** The original refused a second connection
  to an account that was logged on. silvermere asks `Disconnect the other connection and log
  in here? (Y/N):` after the right password; `Y` closes the other connection as a hang-up
  does and logs in here, `N` refuses as before (`net.login_takeover = true`; `false` keeps
  the plain refusal). Connections that died without closing are also found by TCP keepalive
  within about two minutes (`net.keepalive_secs`). See [auth.md](auth.md#the-dialogue),
  [net.md](net.md#dead-connections).
- **Moderation from outside the game.** The original had no way to keep a player out besides
  deleting him. silvermere's sysop can disconnect a player, send him a line, mute him, hold him
  in the jail room until a set time, ban his account or an IP address or block, and close the
  realm to all but sysops, from `silvermere sysop` or the admin API; each is stored and holds
  across restarts. The sysop can also watch a player's screen and type as them, unseen, and run
  the game's own `SYSOP` commands without logging in. See [admin-api.md](admin-api.md#moderation),
  [cli.md](cli.md#silvermere-sysop).
- **Open signup.** Anyone may create an account with `NEW` (`game.open_signup = true`);
  [signup code](../crates/silvermere-auth/src/signup.rs). Set it to `false` and only a sysop can.
- **Inactive timeout 3600 seconds.** `game.inactive_secs = 3600`. The login dialogue has its own
  timeout, `net.login_timeout_secs = 300`.
- **`go nightblack portal` moves the player.** In the Negative Power Plane (8/984) the long phrase
  `go nightblack portal` now teleports to 1/2683 like `go portal`, `enter portal` and
  `enter nightblack portal`. In the original that line lacked its `teleport`, so it showed the
  portal messages and did nothing. The fix is applied as content loads, only to the exact stock
  line ([code](../crates/silvermere-engine/src/stock_faults.rs)).
- **Add-ons are on by default.** `game.addons = ["all"]` replaces the add-on codes and DLL hooks.
- **The BBS menu is a shim.** `compat.bbs_menu = true` shows the `Make your selection (X to exit):`
  menu that legacy login scripts expect; `M` enters MajorMUD, `X` logs off
  ([menu code](../crates/silvermere-engine/src/state/menu.rs)). Set it to `false` to go straight to the `[MAJORMUD]:` menu.
- **The daily cleanup runs with everyone on line.** The original's BBS took the system down at its
  cleanup hour. silvermere runs the same four passes (gang-house tax, the floor sweep, evil
  forgiveness and the session minutes, empty gangs) in the process at `game.cleanup.at` (default
  `"03:00"` local): nobody is logged off, refused or told. A player standing in a house that closes
  sees the notice and the new room at once instead of at the next login
  ([cleanup code](../crates/silvermere-engine/src/cleanup/mod.rs)). Because the original came back
  up after its cleanup, its start-up reset of the rooms also ran every night; silvermere's
  cleanup ends with that same reset, so the server never needs a restart for it: each room's
  recent-kill and found-hidden-item markers are cleared, its placed items that are gone are put
  back (the alder chest of the Hidden Keep Treasure Room, for example), Doors, Gates and Key exits
  lock, disarmed traps re-arm, found hidden exits hide again and Timed exits restart their timer.
  Players standing in a room are not told; a door that locks under them is simply locked. Shop
  slots with no restock interval also get start-up's one roll (topped up, or cut back to their
  ceiling); timed slots keep their own queued restocks. The start-up's Shop-room fill and top list
  build follow: each Shop room gets its keeper back and its pool's monsters up to its cap, and
  players there see them arrive. A Shop room whose monsters were killed shortly before the cleanup
  is refilled too, as it was after the original's restart. The top list is rebuilt, so a character
  taken off it or a sysop's experience edit shows the next day. The report and the `cleanup.complete` audit line count the
  placed items put back, the exits reset, the shop slots topped up, the monsters placed in Shop
  rooms and the top list's entries.
- **Room scans reach rooms past 50 gaps.** The start-up room pass and the daily cleanup walk
  each map up to its highest present room before ending the scan, so rooms on sparse or custom
  maps past 50 missing room numbers are reset, swept and initialised. The original ended a map's
  scan at its 50th missing room number and never reached those rooms. Stock maps are dense
  `1..=N`, so they produce the same room sequence and start-up slice boundaries as before.
- **A gang shop's takings need an owner in the game or a book.** Bank books belong to accounts, so a
  sale pays an owner who has a book at the gang bank, or who is on line (a new book is opened). The
  original opened a book for any name, an offline owner or an empty one too; that money is lost here.
- **Groups, following and dragging are not saved.** They live in the session only.
- **Name validation finishes at once** instead of over several polling passes, with the same message.
- **`set utf8 on`.** A player can switch a session to UTF-8 output; the default stays CP437
  ([session code](../crates/silvermere-engine/src/player_session.rs)).
- **Configuration** is TOML and `SILVERMERE_*` environment variables instead of `WCCMMUD.INI` and the
  `WCCMMUD.MSG` options. Out-of-range values are rejected, not clamped ([config.md](config.md)).
- **Logs** are `tracing` output, text or JSON, in place of the old log files.
- **Shutdown** saves every character on SIGTERM ([metrics.md](metrics.md#shutdown-and-backups),
  [test](../bin/silvermere/tests/shutdown.rs)).
- **The character editor** is the original's line-mode path. The full-screen ANSI editor is not built yet.
- **FEEDBACK is an audit event, not mail.** The original mailed the comments to WCC support through
  the BBS's mail. silvermere has no BBS mail: the same text
  ("user-id -- name (map/room)", `INP:` and the typed line, the version) goes out as a `feedback`
  audit event and on the `audit` log target. The player still reads "email sent"
  ([comms code](../crates/silvermere-engine/src/commands/comms.rs)).
- **The text files are installed by import, and kept.** The original's install step `WCCMISC.BAT`
  unpacked the gang house, emblem, banner, statue and stone descriptions with `pkunzip -o`,
  overwriting any edited copy, and the DLL read them (and the map files) from the BBS directory on
  every use (`tfsopn`). `silvermere import` writes them into `data/assets/` and
  keeps files already there unless `--overwrite-assets`, so a sysop's edited descriptions survive a
  re-import; the server reads the directory once when it starts ([import.md](import.md#assets)).
- **`FILE DESCRIPTION` text follows MBBSEmu's text-file scanner** *(inferred)*. The kernel's
  `tfsrdl`/`tfspfx`/`tfspst` behaviour is not known, so silvermere does what MBBSEmu does:
  each line loses its leading and trailing blanks, and the file's text ends at its first blank
  line. A real GSBL kernel may differ ([room code](../crates/silvermere-engine/src/display/room.rs)).
- **The active-monster sentinel 65535 is not a monster.** Silvermere skips 65535 when
  allocating a new active-monster number, ignores records numbered 65535 on load, never
  frees a record numbered 65535, and returns no monster for that number
  ([active-monster code](../crates/silvermere-engine/src/monsters/active.rs)).
- **MAP sends a `%` as it stands.** The original passed each line of a room's map file to `prf` as its
  format string, so a `%` in the file was read as a format. silvermere sends the
  line literally; no stock map file has a `%` ([info code](../crates/silvermere-engine/src/commands/info.rs)).

## MajorMUD Plus

The add-on's runtime is native; its long screens stay the add-on's own text. With the package
file installed they are loaded as an optional fifth message file. Only the short lines,
prompts and replies are committed. Everything not listed here follows the add-on, including
its stock quirks: an empty description save still charges, a failed payment redraws the
attempted text under the warning, `A` always answers `Done.`, a registry lookup is by first
name only, and a new character reusing a name inherits that name's registry. The 2026-12-06
and 2026-12-08 MBBS v10 recordings of stock Plus
([`tests/captures/plus-v10/`](../tests/captures/plus-v10/README.md)) confirm the menu
markers, the Plus prompt, the registry card and labels, the charge prompt, the unapproved
warning, the life price and cap, and those quirks. The second set is not one uniform
configuration: the charge ran in `plus-registry-charge`, approval in
`plus-describe-approval`, and the life in the `plus-life-purchase*` scenarios, with the other
options off; each README names the options it ran under. A registry line is cut to 60
characters; a card prints only the lines that exist; a listing is printed in one burst. The
card's 15 columns are only ever exercised with shorter values, so its cut is not recorded.
See [the engine note](engine/majormud-plus.md).

| Original | silvermere | Why |
|---|---|---|
| Add-on activation codes | `game.addons` containing `"all"` or `"plus"` | licensing replaced by the existing add-on switch |
| `SYSOPKEY` names the sysop key | the existing sysop role and `sysop_keys` | no separate key |
| The add-on's options are re-read on a BBS reload | `[game.plus]` is read at startup; `SYSOP RELOAD` leaves it as it was, so a change needs a restart | the automatic host reload is not carried |
| The option records in the add-on's message file | ignored; `[game.plus]` owns every value | one source for configuration |
| A description is stored and printed verbatim, ANSI included | ANSI and C0 control bytes are stripped and non-CP437 text is refused | terminal-safety |
| The host's description editor: ANSI `LINEDT` (`^G` save, `^O` quit with a confirmation, `^X` line editor, `^T` topic, `^R` help, `^U`/`^D` paging, `^Z` config), else the Worldgroup `EDITOR OPTIONS:` menu | a port-only full-screen editor on non-scrolling ANSI terminals of at least 80x23 (Mudlet and other scrolling-log clients get a `:`-per-line fallback); Ctrl-G saves, Ctrl-O or Escape aborts without a confirmation | the host editor is not carried, and only the stock menu's list and save options were recorded |
| A description costs credits, copper and membership days, and the shipped text says "off your membership" | credits and days are dropped; the prompt is `This will cost you N copper.`; `desc_copper = 0` makes edits free, and only copper is charged if a sysop sets it. A short credit balance is refused, while the copper is taken as far as it goes; here a short copper balance is refused instead, since copper is the only currency carried | no BBS credits or memberships |
| A life costs credits, copper and membership days, and the shipped text says "from your membership" | credits and days are dropped; the prompt is `This will cost you N copper.`; only `life_copper` is charged (default 10000), and the purchase is off by default (`buy_life = false`, which also hides the `[L]` line) because the original's `BUYLIFE` is a credit price, not a switch | no BBS credits or memberships; lives are therefore cheaper and opt-in |
| A pending description is mailed to `APPRUSER` | a log line and the sysop's `L` listing | no BBS mail |
| The only `MUDREG` is the BBS-global `/mudreg`; in-realm `MUDREG` is parsed as speech | the in-realm `MUDREG` command (there is no BBS-global command) | the port has no BBS-global commands; the in-realm command is a designed difference |
| The registry card is an editable message-file template | the card is committed layout; the ten labels, prompts and value colour come from `[game.plus]` and are printed verbatim | the catalogue has no column widths; the labels remain sysop-editable |
| The description, sysop and registry screens are message-file text, and the information screen carries the stock copyright line | `WCCMMPLS.MSG` supplies them (the stock package ships it, so the import installs it, a start-up adds it where it is missing, and `--plus` replaces it); a placeholder shows without it, and the information screen's copyright line is dropped | the same policy as the base I/C/A screens; the stock copyright line is what is dropped |
| The add-on's offline utilities: action editor, database merge, contest tools, registry/description clearing | not carried | this is the runtime add-on only |

## Kept exact

These match the original and are checked against it.

- Screens and message text, the prompt and statline, and their modes
  ([text.md](text.md)).
- Every formula: combat, spells, regeneration, experience, prices
  ([rules code](../crates/silvermere-rules/src/lib.rs)).
- Timer periods and the order of work in each tick ([engine.md](engine.md)).
- Spawn rules ([spawn code](../crates/silvermere-rules/src/spawn.rs)).
- The pending command queue and command delay
  ([pending code](../crates/silvermere-engine/src/commands/pending.rs)).
- Flood control and the inactivity kick with its two strikes.
- Hang-up penalties (`PUNHUP`, `MINHUPHP`, `MAXHUPHP`, `MAXHUPIT`)
  ([hang-up code](../crates/silvermere-rules/src/hangup.rs)).
- The MajorMUD menu, all `set` options, the in-game sysop commands (minus licensing), help topics,
  and the world data: rooms, items, monsters, spells, shops, texts, actions ([import.md](import.md)).
- The Crystal Lake and the Ancient Galleon (map 17), as the stock data has them
  ([galleon tests](../crates/silvermere-testkit/tests/stock_galleon.rs)). At level 50 and above,
  a third of the lake never sweeps a player aboard the galleon and another third almost never
  does: row to the waters near the Arlysia docks to be found by it. Every lake room has a way
  there by ordinary moves.

## Not the same numbers

The original's random sequence is not reproduced. The distributions are the same, so fights
and drops behave alike over time, but a given seed does not give the original's rolls
([rng code](../crates/silvermere-rules/src/rng.rs)). `serve --seed N` makes a run repeatable.

## Sysop commands and menu (T-055)

| Original | silvermere | Why |
|---|---|---|
| `SYSOP LANCE` prints `Demo mode enabled`, `Reg# %s`, `IP: :%s:`, `SBBS Active` | only `Lcon` and `Death Setting` | registration and host diagnostics |
| `SYSOP INITIALIZE [rate [RECOVER]]` and its help line | `Command not recognized.`; the help line is gone | rebuilt the record caches; there are none |
| `SYSOP EMULATE` / `NOEMULATE` | `Command not recognized.` | the autoplay test mode, deleted outright; unreachable in 1.11p anyway (developer level 2) |
| `SYSOP GOTO RHUDAUR/KHAZARAD/LOSTCITY` refused with `You must purchase the ...` without the add-on | the move always happens | add-on activation is licensing |
| `CODEC_OF_TWINKS` = 78, developer mode (a registration-number check), developer level 2 and the "beta" check of DUMP | the `DEBUG` permission | licensing and build switches; the developer sub-commands stay reachable for whoever holds `DEBUG` |
| every demo-mode guard | none | demo mode is licensing |
| `CONFIGURE SHOW`'s `Normal Credit Consumption`, `Exempt Credit Conusmption`, `Free time for exempt users` | not printed | no BBS credits |
| `CONFIGURE SHOW`'s `pollrate`, `initrate`, `Logfile` | `0`, `0`, `tracing` | the record caches' pace and the log file do not exist; the lines stay for scripts |
| `CONFIGURE SHOW`'s `Monster Generation Rate` and `Minutes before regenerating` (developer mode only) | printed for a `DEBUG` holder | the original's developer mode is a registration-number check that MBBSEmu does not satisfy even with `CODEC_OF_TWINKS=78` (live m4, 2026-10-16: the original prints neither); the m4 differential counts the two lines as a T-055 divergence on silvermere's side |
| `BUFFERS` statistics | the record counts the world holds | no caches |
| `REPORT MEMORY` did nothing | the process's resident set | a real figure in place of an empty line |
| `SYSOP MAP` drew into a temporary map file (never written) and the screen | the screen | the file was never used |
| the log file / `shocst` | `tracing` targets `mmlog` / `audit` and an `events` row `sysop.<keyword>` | no log file or host audit trail |
| the sysop status line on the console | none | a developer-mode console display |
| menu `U - Apply an update` | not shown, the key gives the prompt again | the importer CLI (T-009) |
| menu `B - Edit the sysop bulletin file`, `E - Edit the wccmmud.ini file` | not shown | the kernel's editors; the config file instead |
| menu `A - Addon module activation codes` | not shown | licensing |
| menu `I`, `N`, `S`: the kernel's `listing` with page breaks | the file from the assets directory, no page breaks | the host's paging |
| the `D` check's `Last logged in on ... BBS Class: %s/%s` line and `Cannot find %s -- Delete?` | not printed / never asked | no BBS account record or classes; a character cannot outlive its account |
| `D` deletes a character that is online | an online character is kept | its next save would bring it back |
| `NEWLIMITED` looks the item name up by the ownership record id (sic) | by the item number | the record ids are database ids here |
| `GOD user INFO` shows the bank books first | not yet | `display_users_bankbooks` writes to its own player; TODO(T-042) |
| `LIST EVIL`'s evil timers | not listed | the timers are T-038's |
| a stray `%` in sysop-edited help or message text (`185% ` in a custom race table) | printed as written | the original used the text as a printf format, so `% ` began a conversion and the player saw something else; only `%s`, `%c` and `%%` mean anything in these files, and a realm's own file no longer fails to load over one (a warning at load counts them) |
