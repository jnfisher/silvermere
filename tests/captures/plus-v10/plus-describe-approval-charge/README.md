# plus-describe-approval-charge

re-editing an unapproved description while approval is required **and** a copper
charge is configured: the first save charges and is unapproved, the re-edit opens
the editor with no price prompt and no charge, an approved edit charges again,
and an aborted edit is free

Recorded 2026-12-09 on an MBBS v10 R34 board (MajorMUD 1.11p-WG3NT,
Plus 1.0e-WG3NT, `Feb 17 2005 11:12:51`) with the board's `WCCMMPLS.MSG`
(`sha256 e4014146`); the stock package copy is `7b722b64`. For this run the
board copy was edited to the options below and loaded (`sha256 0c78a396`);
`WCCMMPLS.MCV` was edited to `1e2e629b` and loaded with it.

Board options in force: `DESCCHRG 0, DESCCOPP 500, BUYLIFE 0, COPPLIFE 0,
DESCLEN 10, NEEDAPPR YES`.

Subject: the sysop account (`sysop`), character **Posys Sysop**, which may
approve its own description from the Plus sysop menu in the same connection.
Starting copper **C0 = 3000** with the approved description
`Delta baseline description for the capture run, one clean line`.

Copper was checked with `WEALTH` in the realm: from the description menu `X`
out to Plus, `X` to `[MAJORMUD]:`, `E` into the realm, `WEALTH`, then `X` and
the silent meditation back to `[MAJORMUD]:`, `*` and `D` back to the menu.
Every quoted copper figure below is from that round trip in the recording,
except the post-abort check, which needed a second connection (see A4).

The BBS login and TOP menu are stripped; `raw.bin` begins at the MajorMUD
banner. This is fidelity evidence, not a replay target.

## Files

| File | Contents |
|---|---|
| `raw.bin` | the server's bytes, CP437 + ANSI, telnet negotiation removed |
| `plain.txt` | `raw_to_lines(raw.bin)` plus one `>>> 'cmd'` marker per send |
| `script.json` | the sends, their byte offsets and the capture's notes |
| `README.md` | this file |
| `sysop.raw.bin`, `sysop.plain.txt`, `sysop.script.json` | a second connection reading the copper after the abort (A4) |

## What it covers

### A1 — a normal save charges and is unapproved

From the description menu, `D` opened the editor and asked

```
This will cost you 0 credits, 500 copper, and 0 days off your membership.
Do you wish to continue?
```

`Y` opened the editor; `Alpha` was typed and saved with `Ctrl-G`. The menu then
showed `Alpha baseline description for the capture run, one clean line` with
`This description has not been approved yet.`, and the `WEALTH` reading was
**2500**: the 500 copper was charged.

### A2 — the unapproved re-edit is free and unasked

Still in the description menu, one `D` opened the editor **directly**: the
recording has no price prompt between the `D` and the editor screen. `Bravo`
was typed and saved; the text became
`Bravo baseline description for the capture run, one clean line` and stayed
unapproved. The next `WEALTH` reading was **2500 — unchanged**.

This is the capture's answer: under `NEEDAPPR YES` with a 500-copper charge, a
re-edit of an unapproved text is free, and the price prompt is not shown.

### A3 — after approval, the edit charges again

`X` to Plus, `S` to the sysop menu, `A`, the account user-id `sysop`, `Done.`
approved the text. `D` from the description menu then asked the price prompt
again; `Y`, `Gamma`, `Ctrl-G` saved it. The menu showed
`Gamma baseline description for the capture run, one clean line` with the
unapproved warning, and the `WEALTH` reading was **2000** — a second 500 was
charged.

### A4 — the charge is taken at save, not at the prompt

The sysop approved `Gamma`, then `D` → `D` asked the price prompt, `Y` opened
the editor, and `Ctrl-O` + `Y` aborted without saving. The abort left the
approved `Gamma` text intact and the menu showed it without the warning.

The in-session realm round trip after the abort was sent from the Plus menu by
mistake (`E` and `WEALTH` answered `Invalid Entry!`), so the post-abort copper
was read on a second connection (`sysop.*`): **2000 — unchanged**. The prompt
does not take the copper; the save does. This matches the port's save-time
deduction.

## Not covered by this board

- BBS credits: `DESCCHRG 0` removes the credit price and its refusal, so only
  the copper moved. The board's prompt still names credits and membership days;
  the port's copper-only wording is a documented difference.
- A save at 0 copper while an unapproved text is being re-edited: the free
  re-edit makes a charge impossible there. `plus-registry-charge` already shows
  the clamped at-0 behaviour on a normal save.
- The full-screen editor's own line-editing commands beyond typing, `Ctrl-G`
  and `Ctrl-O`; only those are exercised.

## The port's rule

The port predicts no prompt and no charge on the unapproved re-edit and a
save-time deduction. The recording agrees on both, so the capture closes the
two source-derived gaps without a code change.
