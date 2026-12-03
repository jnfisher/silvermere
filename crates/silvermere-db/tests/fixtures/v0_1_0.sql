-- The data a first release (v0.1.0) database held, loaded into the schema of
-- migrations 0001 and 0002 before every later migration runs. Static SQL on purpose:
-- a fixture built through the current repositories would name columns a later
-- release added. Regenerate only when the oldest supported release moves.

INSERT INTO accounts (id, username, password_hash, email, created, last_login, flags)
VALUES (1, 'Mira', '', NULL, '2026-10-18T00:00:00Z', NULL, 0);

INSERT INTO account_roles (account_id, role) VALUES (1, 'player');

INSERT INTO characters (id, account_id, userid, firstname, lastname, exp, title, race, class, level, basint, baswil, basstr, bashea, basagi, bascha, intel, wil, str, hea, agi, cha, maxhp, hp, maxwgt, wgt, maxenergy, energy, poison, maxmr, mr, map, room, light, hunger, thirst, ninvslots, nkeyslots, qflags2, hpbonus, manabonus, expbil, exprem, nspellslots, evil, lawful, verbose_mode, bchannel, fasttalk, statline, hidden, perception, stealth, martial, thievery, maxmana, mana, spellcast, traps, disarm, picklocks, tracking, copper, silver, gold, platinum, runic, weapon, autoengage, lives, aided, rank, lighttime, readied, delay, roomlight, gang, hairlen, haircol, eyecol, paging, cp, suicpw, attackers, status, movedir, dragging, totalcp, immortal, pagecnt, pagemax, settings, gossmax, auctmax, gosscnt, auctcnt, encumpct, avbonus, acbonus, dmgbonus, mabase, arenahp, qflags, version, msglevel, pvpcnt, randomhp, resttick, critbonus, drbonus, drpct, energyuse, shield, defmod, sesstime, lifemins, moves, lastdate, status2, palette, deathdate, flags, sex, healrate, manarate, racechg, lastmon, lastmoncnt, pvptimer, medtick) VALUES (1, 1, 'Mira', 'Mirabel', '', 0, '', 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2140, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, '', 0, 0, 0, 0, 0, '', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 22, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);

INSERT INTO rooms (id, map, room, name, desc0, desc1, desc2, desc3, desc4, desc5, desc6, mapfile, room_type, shopnum, minlevel, maxlevel, genmonster, light, ganghouse, maxmonsters, mongroup, flags, deathroom, huproom, cmdtext, regendelay, areamax, ctlroom, specmon, protmsg, picktrap, roomspell) VALUES (1, 1, 2140, 'The Old Road', 'A quiet road.', '', '', '', '', '', '', '', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);

INSERT INTO room_state (room_id, copper, silver, gold, platinum, runic, hidcopper, hidsilver, hidgold, hidplatinum, hidrunic, owner, specalive, foundmask, lastkill, areacount, searchers, nummonsters) VALUES (1, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0, 'Mira', TRUE, 0, 0, 0, 0, 0);

INSERT INTO character_abilities (character_id, slot, ability, value) VALUES (1, 0, 1, 3);
INSERT INTO character_spells_cast (character_id, slot, spell, value, rounds) VALUES (1, 0, 1, 5, 3);
INSERT INTO character_inventory (character_id, slot, item, uses) VALUES (1, 0, 1, 4);
INSERT INTO character_keys (character_id, slot, item, uses) VALUES (1, 0, 1, 4);
INSERT INTO character_spellbook (character_id, slot, spell) VALUES (1, 0, 1);
INSERT INTO character_trail (character_id, slot, map, room) VALUES (1, 0, 1, 2140);
INSERT INTO character_worn (character_id, slot, item, uses) VALUES (1, 0, 1, 4);
INSERT INTO room_exits (room_id, slot, direction, target, exit_type, par1, par2, par3, par4)
VALUES (1, 0, 0, 2139, 0, 0, 0, 0, 0);
INSERT INTO room_floor_items (room_id, hidden, slot, item, uses, count) VALUES (1, FALSE, 0, 1, 4, 2);
INSERT INTO room_monsters (room_id, slot, active_monster) VALUES (1, 0, 1);
INSERT INTO room_placed_items (room_id, slot, item) VALUES (1, 0, 1);

INSERT INTO world_import (id, started_at, finished_at)
VALUES (1, '2026-10-18T00:00:00Z', '2026-10-18T00:05:00Z');
