# MajorMUD Plus on MBBS v10 — captures

Byte-level captures of the stock add-on on an **MBBS v10 R34** board, used as
the behavioural oracle for silvermere's MajorMUD Plus support. They are kept
apart from the twelve T-005 captures beside them: those replay the stock game
under MBBSEmu, while these come from the real NT host (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT, `Feb 17 2005 11:12:51`), where the add-on receives input
normally.

| Scenario | What it shows |
|---|---|
| [`plus-menu`](plus-menu/README.md) | the `[*]` line, `*` and `*junk`, the Information screen, `Invalid Entry!` and the non-sysop `A` repaint |
| [`plus-describe`](plus-describe/README.md) | the description menu with no text, the About screen, the full-screen editor (Ctrl-G save, Ctrl-O abort and confirm) |
| [`plus-describe-line-mode`](plus-describe-line-mode/README.md) | the same description menu with ANSI off: the host's `EDITOR OPTIONS:` menu and its save |
| [`plus-registry`](plus-registry/README.md) | the registry menu, editor and card: all ten labels, all ten lines, Age 42, save, and the card by first name |
| [`plus-registry-lookup`](plus-registry-lookup/README.md) | `L sysop` (account user-id) gives `User not found!`, `L Test` prints the card, and an empty search starts at `a` |
| [`plus-registry-search-empty`](plus-registry-search-empty/README.md) | a registry search at `Z` answers `No registry entries found!` twice |
| [`plus-life`](plus-life/README.md) | the life price prompt, a decline, and the nine-life cap |
| [`sysop-plus-tools`](sysop-plus-tools/README.md) | the sysop menu: `V` with and without a record, `A` with and without a name, and the empty listing |
| [`plus-registry-field-limits`](plus-registry-field-limits/README.md) | a 70-character line is cut to 60 on entry, and a lone `.` clears it |
| [`plus-registry-invalid-entry`](plus-registry-invalid-entry/README.md) | an out-of-range field number (`99`, `12`, `Z`) is silent: the settings redraw with no `Invalid Entry!` |
| [`plus-registry-partial-card`](plus-registry-partial-card/README.md) | a card prints only the lines that exist, and Age 0 prints the start age |
| [`plus-registry-key`](plus-registry-key/README.md) | `L kore` (account user-id) answers `User not found!` while `L Aldric` (first name) prints the card |
| [`plus-registry-stop-early`](plus-registry-stop-early/README.md) | the listing prints the hint, every name and the count in one burst; there is no early stop |
| [`plus-registry-sysop-remove`](plus-registry-sysop-remove/README.md) | the sysop `R` line, the prompt, and the same answer for an existing and a missing name; `L` afterwards still prints the card |
| [`plus-registry-inherit`](plus-registry-inherit/README.md) | a recreated character with the same first name inherits the removed character's row |
| [`plus-mudreg-speech`](plus-mudreg-speech/README.md) | in-realm `MUDREG` is parsed as speech |
| [`plus-registry-charge`](plus-registry-charge/README.md) | the description charge prompt, an empty save that still charges, and the copper effect |
| [`plus-describe-approval`](plus-describe-approval/README.md) | a saved description is unapproved: `V` shows the warning, `L` lists it, `A` approves, `V` then hides the warning |
| [`plus-life-purchase`](plus-life-purchase/README.md) | a successful purchase with enough copper |
| [`plus-life-purchase-poor`](plus-life-purchase-poor/README.md) | 6,000 copper: `Y` refuses the purchase |
| [`plus-life-purchase-prefix-y`](plus-life-purchase-prefix-y/README.md) | `y` buys a life |
| [`plus-life-purchase-prefix-ye`](plus-life-purchase-prefix-ye/README.md) | `ye` buys a life |
| [`plus-describe-approval-charge`](plus-describe-approval-charge/README.md) | with approval and a copper charge on: an unapproved re-edit opens free and unasked, the copper is taken at the save, and an abort is free |
| [`plus-plusmenu-a-sysop`](plus-plusmenu-a-sysop/README.md) | a sysop's `A` answers a plain `Not implemented yet.` and leaves the Plus menu silent |

Every directory holds `raw.bin` (the server's bytes, CP437 + ANSI, telnet
negotiation removed), `plain.txt` (`raw_to_lines(raw.bin)` with `>>> 'cmd'`
markers), `script.json` (the sends and their offsets) and `README.md`.

The BBS login and TOP menu were stripped: each capture starts at the MajorMUD
banner after `/GO MUD`, and the first send is the scenario's first key. The
add-on's `WCCMMPLS.MSG` is not in this tree; a plain `silvermere import` installs the stock
package's copy (the board's was `e4014146`, the package's `7b722b64`), and
`silvermere import --plus PATH` replaces it with a licensed one.

The 2026-12-06 board was configured for free, instant use (`DESCCHRG 0`,
`DESCCOPP 0`, `BUYLIFE 0`, `COPPLIFE 0`, `DESCLEN 10`, `NEEDAPPR NO`), which is
not the package default, so the 2026-12-08 set re-recorded the charge, an
unapproved description, the listing and a successful life purchase with those
options changed; each README names the options it ran under. The 2026-12-09
pair (`plus-describe-approval-charge`, `plus-plusmenu-a-sysop`) turned the
charge and approval on together and recorded the free unapproved re-edit, the
save-time deduction and the sysop main-menu `A`. The catalogue card is still
only exercised with values shorter than its 15 columns.
