# plus-registry-sysop-remove

the sysop registry remove path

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

- the sysop registry menu has `[R] . Remove a Registry entry`
- `R` asks `Remove which user?`
- an existing name answers `Removed custom registry for Test`
- the card still prints after removal, with the empty labels omitted and Age 17
- a missing name answers `Removed custom registry for Nobody`

## Not covered by this board

- (nothing beyond the board options above)
