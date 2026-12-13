-- ============================================================================
-- MajorMUD Plus: character registries
-- ============================================================================

-- A character registry, keyed by the character's first name as the add-on keys it. It has no
-- account key and no cascade: a registry outlives its character and account until a sysop
-- removes it, and a new character with the same first name inherits it.
CREATE TABLE character_registries (
    firstname  TEXT    NOT NULL COLLATE NOCASE, -- the character first name, key, unique case-insensitive
    age        INTEGER NOT NULL DEFAULT 0, -- 0 = derive it from time played
    line0      TEXT    NOT NULL DEFAULT '', -- custom line 1
    line1      TEXT    NOT NULL DEFAULT '', -- custom line 2
    line2      TEXT    NOT NULL DEFAULT '', -- custom line 3
    line3      TEXT    NOT NULL DEFAULT '', -- custom line 4
    line4      TEXT    NOT NULL DEFAULT '', -- custom line 5
    line5      TEXT    NOT NULL DEFAULT '', -- custom line 6
    line6      TEXT    NOT NULL DEFAULT '', -- custom line 7
    line7      TEXT    NOT NULL DEFAULT '', -- custom line 8
    line8      TEXT    NOT NULL DEFAULT '', -- custom line 9
    line9      TEXT    NOT NULL DEFAULT '', -- custom line 10
    updated    INTEGER NOT NULL -- Unix seconds UTC of the last change
);

-- First names are unique case-insensitively, as the character table's are.
CREATE UNIQUE INDEX character_registries_firstname ON character_registries (firstname);
