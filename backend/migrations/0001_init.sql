-- Schema version 1: the skill sets this Installation knows, the folders they are mapped to, and
-- this Installation's own settings. Later versions add tables in new migration files; never edit
-- a migration that has shipped.

CREATE TABLE skill_sets (
    -- A random 128-bit ID, as 32 lowercase hexadecimal characters.
    id TEXT PRIMARY KEY NOT NULL CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    -- Unix milliseconds.
    created_at INTEGER NOT NULL
) STRICT;

-- At most one folder per skill set on this Installation. Unmapping deletes the row, never the folder.
CREATE TABLE mappings (
    skill_set_id TEXT PRIMARY KEY NOT NULL REFERENCES skill_sets (id) ON DELETE CASCADE,
    -- An absolute path on this computer.
    folder TEXT NOT NULL UNIQUE,
    mapped_at INTEGER NOT NULL
) STRICT;

CREATE TABLE settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
) STRICT;
