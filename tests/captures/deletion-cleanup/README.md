# Capture: deletion-cleanup

Permanent character deletion on the original: a leader of a gang (Wolves) with a 523-copper bank book at the Bank of Godfrey dies on the last life to an Ebon Blade assassin; after reconnecting, Topten Gangs no longer shows the gang, and the account's next character (Alicia) at the bank sees no balance and cannot withdraw. Alicia then founds Ravens, deposits 523 copper, and rerolls; the next character (Robert) sees no gang and no balance either.

| | |
|---|---|
| Server | original `WCCMMUD.DLL` (sha256 `e308533696e1e64cf52715921d94d4245f4708f56ea048e4f7c6ec9b564b725f`) under MBBSEmu v1.0-alpha-090826, telnet 2323 |
| Captured | 2026-12-24 12:26 |
| Terminal | no NAWS answer (MBBSEmu default 80x24, ANSI on) |
| Character | user sysop, name Sysadm Operator (then Alicia and Robert), race Human, class Warrior, level 1 |
| raw.bin | 47747 bytes, 88 `ESC[79D`, 0 `\x01` |
| Steps | 113 (101 sends) |

## Notes

- Needs the developer code on the original (CODEC_OF_TWINKS=78), the WCCSYSOP BBS key on the sysop account and the stock death_hp -200; the sysop account's character Sysadm Operator already exists (m4/setup/orig-sysadm).
- The bank is the Bank of Godfrey (1:297), reached with SYSOP EXPRESS_TRAIN for deposits and withdrawals; the bank balance is read with BANKBOOK 8 in the quiet Village Entrance (1:2140), away from the bank's wandering guardsman. The death is in the quiet Sysop Support Chamber (1:164), where sysop monster 989 summons the Ebon Blade assassin; later steps avoid that chamber so the surviving assassin is not met again.
- SYSOP BUFFERS SAVE writes the original's record buffers to disk before each deletion, so the bank book is in WCCBANKS when the character is deleted (without it the original's cached copy survives; the differential scenario ignores that step's buffer statistics).
- After the last-life death and the reroll the original leaves the old connection in a mortally-wounded state that refuses menu commands, so the capture reconnects; the account's character is gone by then.
- Alicia and Robert are created mid-capture through the same full-screen editor as Sysadm; the profile restores the previous given and family name, so the new given name is typed over the old one. The creation steps wait for quiet rather than a cursor position, which the two form libraries place differently after a redraw.
- The capture holds the three connections back to back; `script.json` has the disconnect offsets.

## Behaviours exercised

- last-life death removes the character's gang membership and disbands the leader's gang
- permanent deletion removes every bank book of the account
- the next character on the same account sees no old balance and cannot withdraw it
- deleting REROLL removes the gang and every bank book too
- the account's next character after the reroll sees neither

## Mask hints

Fields the comparer masks before a byte comparison (also in `script.json` `mask`):

- `\(Dec 30 2005 14:20:05\)`: build stamp of the DLL (mud_title)
- ` \[\d+ game minutes left\]| \[Last chance\]`: menu time-left suffix
- `[A-Z ]\x08`: direction names' random capital letter and backspace
- `\[HP=-?\d+(?:/(?:MA|KAI)=-?\d+)?`: the prompt's hit point and mana numbers
- `(?:slices|slashes|lunges at|stabs|bites|claws|hits) you.*?\d+ damage|for \d+ damage`: fight damage numbers
- `\d{2}[/-](?:\d{2}|[A-Z]{3})[/-]\d{2}`: the gang's founding date in TOP GANGS (the run's date)
- `[-\\|/]\x08`: name-validation spinner frames

## Unclassified lines

Lines of `plain.txt` the pattern registry reports as `unknown`. `tests/test_captures.py` allows exactly these.

With game data (`Registry.load()` with a staged `test/run/built`):

```
!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!! 100                  Alicia                  Operator                  Human                  Warrior    40    100    40    40    100    40    40    100    40    40    100    40    40    100    40    40    100    40               short               black               black    SAVE                                                                               Robert                                                                               Robert                  Operator 100                                                                               Operator    40    50  90                                                                 50    40  90                                                                 40    50  90                                                                 50    40  90                                                                 40    40  90                                                                 40    40  90                                                                 40    40    50  80                                                                 50    40  80                                                                 40               short               SHORT                                                                            SHORT               black                                                                            black               black                                                                            black    SAVE                                                                 SAVE
!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!! 100                  Sysadm                  Operator                  Human                  Warrior    40    100    40    40    100    40    40    100    40    40    100    40    40    100    40    40    100    40               short               black               black    SAVE                                                                               Alicia                                                                               Alicia                  Operator 100                                                                               Operator    40    50  90                                                                 50    40  90                                                                 40    50  90                                                                 50    40  90                                                                 40    40  90                                                                 40    40  90                                                                 40    40    50  80                                                                 50    40  80                                                                 40               short               SHORT                                                                            SHORT               black                                                                            black               black                                                                            black    SAVE                                                                 SAVE
-=-==-=-=-=-=-=-=-=-=-
/SYS to access SYSOP commands
1. Ravens              Alicia         1    24/12/26
1. Wolves              Sysadm         1    24/12/26
Active Monsters: Size: 21    Used: 3     Hits: 7     Miss: 3     Mod: 3
Active Monsters: Size: 21    Used: 4     Hits: 34    Miss: 4     Mod: 2
Are you sure (Y/N, or R to re-logon)? Y
Bankbooks:       Size: 6     Used: 0     Hits: 1     Miss: 1     Mod: 1
Bankbooks:       Size: 6     Used: 0     Hits: 5     Miss: 1     Mod: 1
Buffer Statistics: (2097179 - 32 Sec)
Buffer Statistics: (4064195 - 62 Sec)
Classes:         Size: 11    Used: 1     Hits: 77    Miss: 1     Mod: 0
Classes:         Size: 11    Used: 11    Hits: 205   Miss: 16    Mod: 0
Do you want to be Lawful?  [Yes/No] N
Done.
Gang created.
Gangs:           Size: 36    Used: 0     Hits: 0     Miss: 1     Mod: 0
Gangs:           Size: 36    Used: 1     Hits: 0     Miss: 3     Mod: 0
Have a nice day...
If you answer YES to this question then you will never be allowed to instigate
Items:           Size: 51    Used: 27    Hits: 133   Miss: 28    Mod: 5
Items:           Size: 51    Used: 51    Hits: 484   Miss: 2093  Mod: 17
Known Monsters:  Size: 41    Used: 41    Hits: 230   Miss: 80    Mod: 15
Known Monsters:  Size: 41    Used: 41    Hits: 546   Miss: 1279  Mod: 26
Make your selection (X to exit): M
Make your selection (X to exit): X
Ok, thanks for calling!
Password: *****
Please choose your class [ ? for help ] : 1
Please choose your race [ ? for help ] : 1
Races:           Size: 11    Used: 1     Hits: 90    Miss: 1     Mod: 0
Races:           Size: 11    Used: 11    Hits: 218   Miss: 14    Mod: 0
Rank Gangname            Leader      Members Created
Remember, this is a very important choice. Once you have chosen Lawfulness,
Rooms:           Size: 51    Used: 10    Hits: 1497  Miss: 1248  Mod: 11
Rooms:           Size: 51    Used: 65525 Hits: 3709  Miss: 4390  Mod: 1
Shops:           Size: 50    Used: 50    Hits: 2     Miss: 200   Mod: 0
Shops:           Size: 50    Used: 50    Hits: 7     Miss: 377   Mod: 0
Spells:          Size: 51    Used: 51    Hits: 17    Miss: 2779  Mod: 0
Spells:          Size: 51    Used: 51    Hits: 8     Miss: 1400  Mod: 0
There are no gangs currently established!
Username: sysop
You must now choose if you want to be a truly 'lawful' citizen of the realm.
[MAJORMUD]: E
[MAJORMUD]: G
[MAJORMUD]: X
any action which would give you evil points, and any player that attacks or
can still attack those with a bad reputation. This option is designed
game, and choosing it for any other reason (Item storage, etc...) is strictly
prohibited.
robs from you will receive three times the regular evil points in return. You
solely for those who want to stay away from the player combat aspects of the
you may not remove this title, unless you start a new character.
```

Additionally without game data (bare checkout, static patterns only):

```
Newhaven, Village Entrance
Welcome to Newhaven! You are standing at the crude wooden gates of the
You are about to terminate this connection!
raiders. You can see small buildings to the north and south, and a dusty path
surrounds the village, to protect against creatures of the night and random
that leads to the west and southeast.
village entrance, in the middle of a dusty path. A low wooden palisade
```
