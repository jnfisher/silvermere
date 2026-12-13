# plus-registry-partial-card

a partial registry card and what Age 0 gives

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

- a card with one line set omits the empty labels entirely
- Age 0 prints the default 17 (STARTAGE) for a character with no played time

## Not covered by this board

- no player command in the registry path showed played time; the card's Age 17 is the STARTAGE default for 0 minutes
