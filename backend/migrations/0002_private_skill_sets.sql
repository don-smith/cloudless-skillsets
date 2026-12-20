-- Schema version 2: private skill sets mapped from folders. Each skill set gets its manifest
-- description, the in-app Agent switch and the folder it was last mapped to (kept after an unmap
-- so the page can say where the files are). Each mapping gets the result of its latest scan, and
-- `files` indexes the files that scan found. Nothing here leaves this Installation.

ALTER TABLE skill_sets ADD COLUMN description TEXT
    CHECK (description IS NULL OR length(description) BETWEEN 1 AND 1000);
-- In-app Agent can use this skill set. On for a skill set created here.
ALTER TABLE skill_sets ADD COLUMN agent_enabled INTEGER NOT NULL DEFAULT 1
    CHECK (agent_enabled IN (0, 1));
-- The absolute path of the folder this skill set was last mapped to on this Installation.
ALTER TABLE skill_sets ADD COLUMN last_folder TEXT;

-- What the latest scan found wrong: NULL, or why the folder could not be used as it is.
ALTER TABLE mappings ADD COLUMN problem TEXT
    CHECK (problem IS NULL OR problem IN ('folder_missing', 'manifest_invalid', 'unreadable'));
-- JSON arrays of strings: the manifest problem codes, the manifest's own ignore patterns, the
-- symbolic links listed and not followed, and the paths that could not be read.
ALTER TABLE mappings ADD COLUMN manifest_problems TEXT NOT NULL DEFAULT '[]';
ALTER TABLE mappings ADD COLUMN manifest_ignore TEXT NOT NULL DEFAULT '[]';
ALTER TABLE mappings ADD COLUMN symlinks TEXT NOT NULL DEFAULT '[]';
ALTER TABLE mappings ADD COLUMN unreadable TEXT NOT NULL DEFAULT '[]';
-- How many entries the ignore rules left out, and whether the scan stopped at its file limit.
ALTER TABLE mappings ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0 CHECK (ignored >= 0);
ALTER TABLE mappings ADD COLUMN truncated INTEGER NOT NULL DEFAULT 0 CHECK (truncated IN (0, 1));

-- The files of a mapped folder as the latest scan found them. Unmapping deletes the rows, never
-- the files.
CREATE TABLE files (
    skill_set_id TEXT NOT NULL REFERENCES mappings (skill_set_id) ON DELETE CASCADE,
    -- Relative to the folder, '/'-separated.
    path TEXT NOT NULL CHECK (length(path) BETWEEN 1 AND 4096),
    sha256 BLOB NOT NULL CHECK (length(sha256) = 32),
    size INTEGER NOT NULL CHECK (size >= 0),
    executable INTEGER NOT NULL CHECK (executable IN (0, 1)),
    -- JSON array of {"line", "label"}: possible secrets, found when the content hash changed.
    secrets TEXT NOT NULL DEFAULT '[]',
    PRIMARY KEY (skill_set_id, path)
) STRICT, WITHOUT ROWID;
