# plus-registry-charge

the description charge prompt, accepting it, saving, and the effect on the character's copper

Recorded 2026-12-08 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT) with the board's `WCCMMPLS.MSG` (`sha256 e4014146`);
the stock package copy is `7b722b64`. For this run the board copy was
edited to the options below and loaded (`sha256 2842fa90`).

Board options in force for this scenario: `DESCCHRG 1, DESCCOPP 500, BUYLIFE 0, COPPLIFE 0, DESCLEN 10, NEEDAPPR NO`.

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

- the prompt is `This will cost you 1 credits, 500 copper, and 0 days off your membership.`
- it is asked when `D` opens the editor, before any text
- saving an empty description still charges 500 copper
- the second save charges again; 2000 copper became 1000 over the two saves
- no charge confirmation is printed; the description menu is the result

## Not covered by this board

- the board has no copper refusal: an empty save stores `<None>` and still charges; its refusal is the credits one, which this board only shows to a non-exempt account
- a non-exempt account is the only way to see the charge; the supplementary `poor.*` connection shows a zero-copper save succeeding

## Supplementary connections

This scenario needed two connections because the same charge was tested on a rich
and a poor character. The main files are the rich one (2,000 copper).

| File | What it shows |
|---|---|
| `poor.raw.bin`, `poor.plain.txt`, `poor.script.json` | the same prompt and a save at 0 copper: it **succeeds**, stores the text and leaves 0 copper |
