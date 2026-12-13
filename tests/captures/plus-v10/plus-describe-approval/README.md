# plus-describe-approval

a saved description is unapproved; a sysop views it, lists it, approves it, and views it again

Recorded 2026-12-08 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT) with the board's `WCCMMPLS.MSG` (`sha256 e4014146`);
the stock package copy is `7b722b64`. For this run the board copy was
edited to the options below and loaded (`sha256 3941ce47`).

Board options in force for this scenario: `DESCCHRG 0, DESCCOPP 0, BUYLIFE 0, COPPLIFE 0, DESCLEN 10, NEEDAPPR YES`.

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

- `V` keys on the account user-id (`Kore`), not the character name (`Aldric`)
- `V Aldric` answers `No description found.`
- `V Kore` prints the description and `This description has not been validated yet.`
- `L` prints `Press <enter> to stop the listing.`, `Kore`, `1 descriptions found.`
- one entry: the hint, the name and the count arrive in one burst (too few rows to say how a longer listing paces)
- `A Kore` answers `Done.`
- `V Kore` again prints the description without the warning

## Not covered by this board

- the player's save was setup on its own connection (the same player save the description menu shows as `This description has not been approved yet.`); it is not in this sysop connection
