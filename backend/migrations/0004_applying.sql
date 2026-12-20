-- Schema version 4: applying incoming revisions.
--
-- `acknowledgements` holds which revisions this Installation's Person acknowledged, per skill
-- set: a revision whose change from the base touches a script is applied only after it. It is
-- local to this Installation and never shared.
--
-- `applies` holds at most one apply per skill set: the revision it brings the mapped folder to,
-- and, once it starts writing, every path it intends to write or delete with the hash it
-- expects there now and the file it writes. A restart finds the row and continues: a path that
-- already holds its target is adopted, a path that holds what was expected is written, and any
-- other path is refused. The base advances only when the folder matches the target.

CREATE TABLE acknowledgements (
    skill_set_id TEXT NOT NULL REFERENCES skill_sets (id) ON DELETE CASCADE,
    revision_id TEXT NOT NULL CHECK (length(revision_id) = 64),
    acknowledged_at INTEGER NOT NULL,
    PRIMARY KEY (skill_set_id, revision_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE applies (
    skill_set_id TEXT PRIMARY KEY NOT NULL REFERENCES skill_sets (id) ON DELETE CASCADE,
    -- The mapped folder when the apply began. A different mapping drops the apply.
    folder TEXT NOT NULL,
    revision_id TEXT NOT NULL CHECK (length(revision_id) = 64),
    -- `apply` (automatic, or after acknowledgement) or `overwrite` (replaces local edits).
    kind TEXT NOT NULL CHECK (kind IN ('apply', 'overwrite')),
    state TEXT NOT NULL CHECK (state IN ('fetching', 'writing', 'failed')),
    -- JSON: the intended result, path by path. Required once writing.
    ops TEXT,
    present INTEGER NOT NULL DEFAULT 0 CHECK (present >= 0),
    total INTEGER NOT NULL DEFAULT 0 CHECK (total >= 0),
    error_code TEXT,
    error_path TEXT,
    created_at INTEGER NOT NULL,
    CHECK (state <> 'writing' OR ops IS NOT NULL)
) STRICT;
