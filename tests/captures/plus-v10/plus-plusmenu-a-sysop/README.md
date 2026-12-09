# plus-plusmenu-a-sysop

a sysop's unadvertised `A` on the Plus main menu: the exact reply, its colour,
and what follows

Recorded 2026-12-09 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT, `Feb 17 2005 11:12:51`) with the board's `WCCMMPLS.MSG`
(`sha256 e4014146`); the stock package copy is `7b722b64`. For this run the
board copy was edited to the options below and loaded (`sha256 0c78a396`);
`WCCMMPLS.MCV` was edited to `1e2e629b` and loaded with it.

Board options in force: `DESCCHRG 0, DESCCOPP 500, BUYLIFE 0, COPPLIFE 0,
DESCLEN 10, NEEDAPPR YES`.

The BBS login and TOP menu are stripped; `raw.bin` begins at the MajorMUD
banner. This is fidelity evidence, not a replay target.

## Files

| File | Contents |
|---|---|
| `raw.bin` | the server's bytes, CP437 + ANSI, telnet negotiation removed |
| `plain.txt` | `raw_to_lines(raw.bin)` plus one `>>> 'cmd'` marker per send |
| `script.json` | the sends, their byte offsets and the capture's notes |
| `README.md` | this file |

## What it covers

The sysop Plus menu has `[L]` (a `BUYLIFE 0` free life; the board treats 0 as
an enabled zero-credit price, not as "off") and `[S]`. Sending `A` answers:

```
Not implemented yet.
```

The reply is **plain text with no SGR** — the menu around it is coloured, the
reply is not. No menu repaint and no `[MUDENT]:` prompt follow it; the screen
sits silent until the next key. Sending `X` then returns to `[MAJORMUD]:`, which
shows `A` left the session in the Plus main-menu state rather than returning it
to the base menu.

The non-sysop `A` is already recorded in `plus-menu` (it repaints the menu with
no message) and was not re-recorded.

## Note on `[L]`

The checklist that planned this run expected no `[L]` with `BUYLIFE 0`. The
board shows it: in the add-on, `BUYLIFE` is a **credit price** and only `-1`
disables the option, so `0` is a free, enabled purchase. The port models this
with its own `buy_life` switch (`false` by default, which hides `[L]`), because
it has no BBS credits; that is the documented difference in
`docs/differences.md`, not a capture contradiction.
