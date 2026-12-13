# plus-life-purchase

a successful life purchase with more than 10,000 copper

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

- the prompt is `This will cost you 1 credits, 10000 copper, and 0 days from your membership.`
- `Y` answers `You have purchased an additional life for your character.`
- the character had 5 lives before and 6 after (STATUS)

## Not covered by this board

- the capture itself does not print the life count; 5 before and 6 after came from STATUS
- the copper refusal and the `y`/`ye` answers, which the sibling directories record

## Sibling connections

The life count and the copper change between attempts, so the refusal and the
prefix answers needed connections of their own. Each is a scenario in its own
directory, so the testkit loads and checks it with the rest:

| Directory | What it shows |
|---|---|
| [`plus-life-purchase-poor`](../plus-life-purchase-poor/README.md) | 6,000 copper, 6 lives: `Y` answers `You cannot afford to purchase a life right now!` (6 -> 6) |
| [`plus-life-purchase-prefix-y`](../plus-life-purchase-prefix-y/README.md) | `y` buys (6 -> 7 lives) |
| [`plus-life-purchase-prefix-ye`](../plus-life-purchase-prefix-ye/README.md) | `ye` buys (7 -> 8 lives) |
