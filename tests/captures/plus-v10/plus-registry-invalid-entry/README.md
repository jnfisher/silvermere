# plus-registry-invalid-entry

an out-of-range registry field number is not refused at all: the settings redraw

Recorded 2026-12-08 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT) with the board's `WCCMMPLS.MSG` (`sha256 e4014146`);
the stock package copy is `7b722b64`. The board copy was loaded.

Board options in force for this scenario: `DESCCHRG 0, DESCCOPP 0, BUYLIFE 0, COPPLIFE 0, DESCLEN 10, NEEDAPPR NO`.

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

- `99` is echoed and then an empty line redraws the settings and reprompts `Choice:`
  with no error text at all; `Invalid Entry!` is not used here
- the same for `12` and `Z`

## Not covered by this board

- (nothing beyond the board options above)
