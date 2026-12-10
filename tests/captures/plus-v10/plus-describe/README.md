# plus-describe

The description menu with no text, the About screen, the full-screen editor (Ctrl-G save, Ctrl-O abort and confirm)

Recorded 2026-12-06 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT) with the board's `WCCMMPLS.MSG` (`sha256 e4014146`); the stock
package copy is `7b722b64`.
The BBS login and TOP menu are stripped; `raw.bin` begins at the MajorMUD
banner. This is fidelity evidence, not a replay target: the port's world,
message text and deliberate differences keep it from being byte-identical.

## Files

| File | Contents |
|---|---|
| `raw.bin` | the server's bytes, CP437 + ANSI, telnet negotiation removed |
| `plain.txt` | `raw_to_lines(raw.bin)` plus one `>>> 'cmd'` marker per send |
| `script.json` | the sends, their byte offsets and the capture's notes |
| `README.md` | this file |

## What it covers

- the description menu with `<None>` and the unapproved warning
- the About screen
- the host's full-screen editor (the port's key map is a documented difference)
- Ctrl-G save and Ctrl-O abort with `Are you sure you want to quit?`

## Not covered by this board

- the description charge prompt and a failed payment (the board had `DESCCHRG 0`,
  `DESCCOPP 0`)
- a saved-but-unapproved description and the paced approval listing (the board
  had `NEEDAPPR NO`)
- a successful life purchase (the character was at nine lives and `BUYLIFE 0`)
