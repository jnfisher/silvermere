# MajorMUD Plus

The official entertainment add-on, implemented natively on top of 1.11p. The runtime is
`crates/silvermere-engine/src/state/plus/`, its short text is in the message catalogue and
prompt file, and its settings are `[game.plus]` ([config.md](../config.md#gameplus)). The
add-on's long screens are the installed `WCCMMPLS.MSG`, loaded like the game's own package
text ([text.md](../text.md)); without that file they show a placeholder.

The add-on is on when `game.addons` contains `"all"` or `"plus"`. With neither, the
`[MAJORMUD]:` menu is byte-identical to the base game and no Plus state exists. The option
records inside the add-on's message file are not read: every value comes from
`[game.plus]`. The section is startup-only, like `game.addons` and the other keys in
[web.md](../web.md#applying-a-change): `SYSOP RELOAD` leaves it as it was, so a change needs a
restart. The original re-read these options when the BBS reloaded; that automatic reload is
not carried.

## State and entry

`SessionState::Plus(PlusStep)` carries the add-on's own steps, so the stock 1.11p substates
are untouched. Each step has an add-on substate number and a log name. The engine routes a
line to `state::plus` while that state is set; the description editor takes keys before the
line dispatch, as the character-creation editor does.

A first word whose first character is `*` opens the menu, so `*` and `*anything` both work.
The `[*] . MajorMUD Plus Extensions` line is inserted after the race-change offer and before
the sysop entry, with its own colours and blank line.

The Plus menu shows the stock NT build version and the literal `{Realm Of Legends}`. `D`
opens descriptions, `R` registries, `I` the information screen and `X` returns to the
`[MAJORMUD]:` menu. `[L]` is shown when `buy_life` is true and `[S]` for a sysop. An empty
line repaints; an unknown entry prints `Invalid Entry!`. `A` is the stock placeholder: a
sysop sees a plain `Not implemented yet.` with no repaint and no prompt
(`plus-plusmenu-a-sysop`), anyone else gets the menu again. A non-sysop `S` also
repaints. The base menu's sysop line stays `[SYSOP] . For Sysop Menu`; the Plus menu's own
line is `[S] . View/Delete Character Descriptions`.

## Descriptions

A description is keyed by the account, as the add-on keys it by the account user-id. The
login gate reads it with the character and registry; the session caches it, so `LOOK` never
reads the store. An approved description is appended to a player's appearance after the
standard description and spell descriptive messages and before equipment; Shadow Stealth and
Shadowform still return early and show none.

The rules are:

- At most `desclen` lines of 80 columns, with `desclen` in 1..=10.
- Trailing padding is removed from the end of the text; internal line padding is kept.
- ANSI and C0 control bytes are stripped and text outside CP437 is refused. The stored text
  is therefore safe to print under the stock wrap.
- Empty text means no description and deletes the row.
- Opening the editor charges when `desc_copper` is non-zero, except for an unapproved text
  while approval is required (the port treats that as already paid for; the
  `plus-describe-approval-charge` capture confirms the original opens the editor with no
  prompt and no charge). The charge is fixed when the prompt is shown, so an approval that
  lands later cannot change it under the edit; the copper is deducted on save, not on the
  confirmed prompt — the same capture aborts after `Y` and leaves the balance unchanged.
  When a charge applies it applies to an empty save too, as in the original. A short copper
  balance is refused with the copper-only wording, redrawing the attempted text under the
  approval warning and storing nothing. The original refuses a short credit balance instead
  and takes the copper as far as it goes; copper is the only currency carried here, so it is
  the one that refuses.
- With `need_approval`, a saved text is stored unapproved. Its owner sees it with the
  warning; `LOOK` shows it to nobody, owner included, until a sysop approves it. Re-editing
  an unapproved text is free while approval is required. Approval changes only the bit.
- A pending save logs `MajorMUD Plus description awaits approval` with the account and
  character. There is no mail system; the sysop's listing is the inbox.

The 2026-12-06 board priced descriptions at zero and ran with approval off. The 2026-12-08
scenarios are not one uniform configuration: `plus-registry-charge` turned the charge on, with
approval off, and recorded the prompt and an empty save that still charges;
`plus-describe-approval` turned approval on, with the charge off, and recorded an unapproved
text under `V`, the approval and a listing with a row. The 2026-12-09
`plus-describe-approval-charge` turned both on and recorded the unapproved re-edit as free
and unasked, the re-charge after approval, and a save-time deduction. Each README names the
options it ran under. A failed copper payment is still the port's own rule, since the
original refuses on credits rather than copper.

The editor is a `desclen` by 80 buffer. On a non-scrolling ANSI terminal of at least 80x23
it is a full-screen editor: printable characters insert, arrows/Home/End move,
Backspace/Delete remove, Enter opens a new line, Ctrl-G saves and Ctrl-O or Escape aborts.
Its status line shows the cursor row and the row count. Smaller or non-ANSI sessions, and
scrolling-log clients such as Mudlet and TinTin++ (named by their GMCP `Core.Hello`), get a
port-only line-by-line fallback: the current text is printed, then a line saying how many
lines it takes and that `.` or `X` alone saves and `Q` quits, then each line is prompted
with `:`. The lines typed replace the whole description: a save before the last row drops
the old text's rows below. Aborting changes nothing and charges nothing.

Stock instead hands the text to the host editor. With ANSI that is the full-screen `LINEDT`
(`^G` save, `^O` quit with `Are you sure you want to quit?`, `^X` line editor, `^T` topic,
`^R` help, `^U`/`^D` paging and `^Z` config); without ANSI it is the Worldgroup
`EDITOR OPTIONS:` menu (`S/A/L/C/H/R/D/I/N/U`). The host editor is not carried, so the port's
key map and fallback are its own. The recording exercised only the menu's list and save
options; the others are not reproduced.

The description menu shows the current text or `<None>`, followed by the approval warning
when the stored record is missing or unapproved. `D` edits, `A` shows the about screen and
`X` goes back to the Plus menu. An invalid entry redraws the description and menu without
the warning when there is no record.

A charge confirmation is shown only when a charge applies. Its copper-only wording replaces
the original's credits-and-membership-days line; the shipped description text uses "off your
membership" for its day clause, while the life prompt uses "from". `Y`, `Ye` and `Yes`
continue, as any case-insensitive prefix of `yes`; anything else returns to the description
menu.

### Sysop description tools

`S` opens the sysop menu. `V`, `D` and `A` ask for an account user-id; `L` lists every
unapproved description in one burst. `V` prints the text and the unapproved
warning; `D` prints the text and deletes it; `A` approves it. Approving an online player
updates that session's cache immediately, so a later `LOOK` is current. `A` prints `Done.`
even when no record exists; that is the original's behaviour, kept on purpose.

`L` prints the stop hint, every name, the count and the prompt when the read answers, as the
approval recording shows; the hint is the add-on's, kept though nothing waits for it. A read
that finds no rows prints the hint and `No descriptions found!`. `V` and `D` reprint their
own prompt on an empty answer; `A` reprints the name prompt without its verb, the add-on's
own inconsistency.

The reads are store requests (`DescriptionLookup` for V/D/A, `DescriptionListing`,
`RegistryLookup` and `RegistryListing`), answered
through `EngineInput::Custom`. A failed or missing read still answers, with no record or an
empty list, and restores the sysop prompt.

## Registries

A registry is keyed by the character's first name, while descriptions are keyed by account.
The row has ten custom lines and an age. It is intentionally not tied to the character or
account: a deleted character leaves its registry until a sysop removes it, a reroll to the
same first name inherits it, and a new character with that name inherits it too. The login
gate reads the row with the character when the add-on is on; a new character's row is read
again when its name is validated (`RegistryLoad`), so a reroll or a reused name starts from
that name's row, not from the previous character's cache or an empty draft. A sysop's
`GOD <user> CHANGE NAME` drops the cache too, so the renamed character starts from the new
name's row. A login whose character came from the engine's queued record (T-075) may hold a
different first name from the gate's read, so it leaves the cache unloaded and the first `E`
reads that name's row. A login the gate did not read (the add-on was off) also stays
unloaded; `game.addons` is startup-only, so turning the add-on on needs a restart, which
reads the row at login.

`E` edits the player's registry. The editor shows `Current registry settings:`, every line
with its number, and the age; age 0 shows `Default based on time played`. A field answer is
cut to 60 characters, a lone `.` clears it, and `X` saves while `Q` discards. A field number
the editor does not know is not refused: the settings and the choice are redrawn, with no
message, as the recording of `99`, `12` and `Z` shows.

`S` lists registry names from a starting letter. An empty answer starts at `A`. The listing
is one burst: `Press <enter> to stop the listing.`, every name, the count and the prompt, so
there is no stop to wait for and the next line is the menu's. `L` looks up a first name and
prints the card; the lookup is by first name only, so an account user-id answers `User not
found!` unless it happens to equal a first name. The card is committed layout: race, sex,
hair colour, hair length and eye colour are cut at 15 characters and padded to 15 columns,
while the other fields are printed as stored. A line left empty is not printed at all. The
ten labels, their colour and the editor prompts come from `[game.plus]` and are printed
verbatim, leading spaces and escapes included. A sysop's `R` removes a registry and clears
an online holder's cache.

The default age is the character's earlier-login minutes divided by `min_year`, plus
`start_age`; the current session's time is not added. A stored non-zero age wins; a row with
no age, or no row at all, prints that derived age (the `Age: 17` a fresh character's card
shows). Reputation uses the same legal-level names as the rest of the game.

`MUDREG <first name>` is the in-realm version of `L`. It answers with the card and the normal
game prompt rather than the registry lookup prompt, and it exists only with the add-on
enabled. In stock the only `MUDREG` is the BBS-global `/mudreg`; typing `MUDREG` inside the
realm is speech. The port has no BBS-global command, so the in-realm command is a designed
difference; see [differences.md](../differences.md#majormud-plus).

## Buying a life

`[L]` is offered when `buy_life` is true. It is off by default: the original's `BUYLIFE` is a
credit price, and credits are not modelled. It first prints the copper-only price and the
confirmation prompt; the stock sentence names credits, copper and days and says "from your
membership", while the port prints only the copper clause. `Y`, `Ye` and `Yes` continue, and
any other answer repaints the Plus menu without another message. The price is fixed when it
is printed, so the amount the player confirms is the amount charged. Only after a yes are the
conditions checked, in this order:

1. no character: `You don't appear to have a MajorMUD character!`;
2. nine lives: `You may not purchase any more lives.`;
3. less carried copper than the price shown: `You cannot afford to purchase a life right now!`;
4. otherwise deduct the price shown, add one life and print
   `You have purchased an additional life for your character.`

Every outcome returns to the Plus menu prompt. `life_copper = 0` makes the purchase free;
`buy_life = false` (the default) hides the option and refuses the `L` command. A successful
purchase saves at the add-on wealth save point.

## Login, persistence and store answers

`Login` carries the account's description and the character's registry, and
`PlayerSession` caches both. Saves and deletes go out as `PersistRequest::Description`,
`DeleteDescription`, `Registry` and `DeleteRegistry`; the engine updates its session cache at
the same call site, so a write failure is logged by the store and does not strand a player.

Offline work is requested through `EngineOutput` variants:

| Request | Answer |
|---|---|
| `DescriptionLookup` | `sysop::on_description_lookup` with an account and record, or none |
| `DescriptionListing` | `sysop::on_description_listing` with the unapproved usernames |
| `RegistryLoad` | `registry::on_load` with the character's registry, or none; `registry::on_load_failed` when the read fails |
| `RegistryLookup` | `registry::on_lookup` with a character and optional registry, or none |
| `RegistryListing` | `registry::on_listing` with the names from a starting letter |

The binary reads the stored rows with any queued character write laid over them (description
and registry writes are direct), and answers with `EngineInput::Custom`. A lookup that fails
answers as a missing record rather than leaving a sysop waiting; a listing that fails answers
as an empty list. A registry load that fails is not an empty registry: an editor waiting for
it is answered with the store-read message and the cache stays unloaded, so the next read
tries again instead of a save writing a default draft over the stored row. A load answer
carries its request's number, so one that a newer `E` or a save has overtaken is ignored, and
an answer that arrives after the player has left the registry menu is ignored, as a
successful one is. `LOOK` itself never reads the store because both records are cached.

## Text and differences

The six long screens come from `WCCMMPLS.MSG`; the catalogue entries are placeholders until
it is installed. The stock package ships it, so the import writes it, and a start-up copies it
from the cached package into a data directory that lacks it (one imported before the add-on
existed), with no command to run; `silvermere import --plus` replaces it with another
edition's copy. The information screen's copyright line is dropped at parse
time, as the base game drops it from the I/C/A screens. Short menu lines, prompts and replies
live in the catalogue and prompt files. The registry card is committed layout, not package
prose.

The add-on's settings are startup-only: `SYSOP RELOAD` re-reads the rest of the game options
but leaves `[game.plus]` (and `game.addons`) as they were, so a change needs a restart. A
description edit keeps the charge its player confirmed when the editor opened, so a sysop's
approval of the pending text cannot turn a free edit into a paid one.
The original's credits and membership-day charges are not modelled, so descriptions are free
by default and lives cost only their copper. The approval mail is a log line and the sysop
listing. The global `/mudreg` verb is the in-realm `MUDREG` command, and the add-on's
activation codes are `game.addons`. The full list of dropped or changed behaviour is in
[differences.md](../differences.md#majormud-plus).

## Tests

`crates/silvermere-engine/tests/plus.rs` covers the menu entry and dispatch, the description
flow and its charges and approval rules, the sysop tools, the registry editor/card/lookup and
the life purchase. `bin/silvermere/tests/plus_screens.rs` renders the six long screens from
the stock package's `WCCMMPLS.MSG`, the copy the import and the start-up install, so CI
checks the shipped screens.
`crates/silvermere-text/tests/package_text.rs` covers the optional package file, its
placeholders and the copyright drop. The engine snapshot pins the placeholder layout and the
short lines; the text snapshots pin the menu lines.

The `tests/captures/plus-v10/` captures of stock Plus cover the menu markers and prompt, the
description menu, the full-screen editor's key bar, the charge prompt, the unapproved
warning, the free unapproved re-edit, the save-time charge, the sysop `A` placeholder, the
life price, cap and success line, the registry labels, card, field limits, editor, lookup,
listing and sysop removal, and the quirks above. They do not reach the registry card's
15-column cut (no stock value is longer than 15) or a listing long enough to pace, so those
stay source-read.
