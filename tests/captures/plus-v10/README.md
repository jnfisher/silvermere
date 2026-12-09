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
| [`sysop-plus-tools`](sysop-plus-tools/README.md) | the sysop menu: `V` with and without a record, `A` with and without a name, and the empty listing |
| [`plus-describe-approval`](plus-describe-approval/README.md) | a saved description is unapproved: `V` shows the warning, `L` lists it, `A` approves, `V` then hides the warning |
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
not the package default, so the 2026-12-08 set re-recorded the approval flow with
`NEEDAPPR YES`, and the 2026-12-09 pair recorded the charge and approval on
together. Each README names the options it ran under. The catalogue card is
still only exercised with values shorter than its 15 columns.
