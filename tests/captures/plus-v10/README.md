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

Every directory holds `raw.bin` (the server's bytes, CP437 + ANSI, telnet
negotiation removed), `plain.txt` (`raw_to_lines(raw.bin)` with `>>> 'cmd'`
markers), `script.json` (the sends and their offsets) and `README.md`.

The BBS login and TOP menu were stripped: each capture starts at the MajorMUD
banner after `/GO MUD`, and the first send is the scenario's first key. The
add-on's `WCCMMPLS.MSG` is not in this tree; a plain `silvermere import` installs the stock
package's copy (the board's was `e4014146`, the package's `7b722b64`), and
`silvermere import --plus PATH` replaces it with a licensed one.

The source board was configured for free, instant use (`DESCCHRG 0`,
`DESCCOPP 0`, `BUYLIFE 0`, `COPPLIFE 0`, `DESCLEN 10`, `NEEDAPPR NO`), which is
not the package default. The description charge, a saved-but-unapproved
description, a paced approval listing and a successful life purchase were
therefore not recorded.
