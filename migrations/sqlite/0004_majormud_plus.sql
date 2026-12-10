-- ============================================================================
-- MajorMUD Plus: character descriptions
-- ============================================================================

-- A player's description, keyed by the account whose character it belongs to. There is one
-- character per account upstream, so the account is the add-on's user-id key. Deleting the
-- account deletes its description.
CREATE TABLE character_descriptions (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE, -- the account
    text       TEXT    NOT NULL, -- the description, lines separated by newlines
    approved   INTEGER NOT NULL DEFAULT 0, -- a sysop has approved it
    updated    INTEGER NOT NULL -- Unix seconds UTC of the last change
);
