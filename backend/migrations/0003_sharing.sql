-- Schema version 3: sharing, publishing and joining.
--
-- `shared_records` is the sealed inbox: every record the record log delivered, exactly as it
-- came, still sealed. Revision plaintext (names, paths, descriptors) is rebuilt by opening these
-- records on each activation and is never stored here. `publications` holds this Installation's
-- own durable intents to share or publish, `joins` the skill sets being downloaded into a folder,
-- and `revision_owners` which revisions this Installation asked the blob store to keep.

CREATE TABLE shared_records (
    ordinal INTEGER PRIMARY KEY AUTOINCREMENT,
    record_id TEXT NOT NULL UNIQUE CHECK (length(record_id) = 64),
    order_key TEXT NOT NULL,
    author TEXT NOT NULL,
    purpose TEXT NOT NULL,
    signature TEXT NOT NULL,
    sealed_record BLOB NOT NULL,
    -- `pending` until opened; then `ready` or why it is not shown.
    disposition TEXT NOT NULL DEFAULT 'pending'
) STRICT;

-- The cursor of the last record committed to the inbox.
CREATE TABLE shared_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    cursor TEXT
) STRICT;
INSERT INTO shared_state (singleton) VALUES (1);

-- One share or publish, from capture to completion. `capture` (the files, name, summary,
-- parent, nonce and time) and `canonical` are cleared once the intent is complete.
CREATE TABLE publications (
    operation_id TEXT PRIMARY KEY NOT NULL
        CHECK (length(operation_id) = 32 AND operation_id NOT GLOB '*[^0-9a-f]*'),
    skill_set_id TEXT NOT NULL REFERENCES skill_sets (id),
    kind TEXT NOT NULL CHECK (kind IN ('share', 'publish')),
    author TEXT NOT NULL,
    capture TEXT,
    canonical BLOB,
    state TEXT NOT NULL
        CHECK (state IN ('captured', 'ready', 'admitted', 'committed', 'complete', 'cancelled')),
    admitted_generation TEXT,
    record_id TEXT,
    error_code TEXT,
    created_at INTEGER NOT NULL
) STRICT;
-- One pending publication per skill set.
CREATE UNIQUE INDEX one_pending_publication ON publications (skill_set_id)
    WHERE state NOT IN ('complete', 'cancelled');

-- The blob descriptor each put returned, so a retry reuses it.
CREATE TABLE publication_blobs (
    operation_id TEXT NOT NULL REFERENCES publications (operation_id),
    sha256 TEXT NOT NULL,
    blob_id TEXT NOT NULL,
    size INTEGER NOT NULL CHECK (size >= 0),
    PRIMARY KEY (operation_id, sha256)
) STRICT, WITHOUT ROWID;

-- Revisions whose files this Installation retains under the owner `revision:<record id>`.
CREATE TABLE revision_owners (
    record_id TEXT PRIMARY KEY NOT NULL CHECK (length(record_id) = 64),
    -- Whether the blob store confirmed the retain.
    retained INTEGER NOT NULL DEFAULT 0 CHECK (retained IN (0, 1)),
    -- Whether the files were asked for ahead of the background order.
    fetch INTEGER NOT NULL DEFAULT 0 CHECK (fetch IN (0, 1))
) STRICT;

-- The revision the mapped folder is based on, on this Installation. NULL for a private skill set.
ALTER TABLE mappings ADD COLUMN base_revision TEXT
    CHECK (base_revision IS NULL OR length(base_revision) = 64);

-- A shared skill set being downloaded into a folder. The folder is reserved: no other mapping
-- may overlap it. On success the row becomes a skill set and a mapping.
CREATE TABLE joins (
    skill_set_id TEXT PRIMARY KEY NOT NULL
        CHECK (length(skill_set_id) = 32 AND skill_set_id NOT GLOB '*[^0-9a-f]*'),
    folder TEXT NOT NULL UNIQUE,
    revision_id TEXT NOT NULL CHECK (length(revision_id) = 64),
    -- What the download waits for now.
    progress TEXT NOT NULL DEFAULT 'queued'
        CHECK (progress IN ('queued', 'waiting_for_key', 'fetching', 'unavailable', 'writing', 'failed')),
    present INTEGER NOT NULL DEFAULT 0 CHECK (present >= 0),
    total INTEGER NOT NULL DEFAULT 0 CHECK (total >= 0),
    error_code TEXT,
    created_at INTEGER NOT NULL
) STRICT;
