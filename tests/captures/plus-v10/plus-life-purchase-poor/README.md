# plus-life-purchase-poor

A life purchase with fewer than 10,000 copper

Recorded 2026-12-08 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT) with the board's `WCCMMPLS.MSG` (`sha256 e4014146`);
the stock package copy is `7b722b64`. For this run the board copy was
edited to the options below and loaded (`sha256 76c965cc`).

Board options in force for this scenario: `DESCCHRG 0, DESCCOPP 0, BUYLIFE 1, COPPLIFE 10000, DESCLEN 10, NEEDAPPR NO`.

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

- the prompt still says `10000 copper`
- `Y` answers `You cannot afford to purchase a life right now!`
- the character had 6 lives before and 6 after (STATUS)

## Not covered by this board

- the capture itself does not print the life count; 6 before and 6 after came
  from STATUS
- a successful purchase and the `y`/`ye` answers, in the sibling
  `plus-life-purchase*` directories
