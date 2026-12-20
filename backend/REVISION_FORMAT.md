# Revision record format, version 1

A revision describes the whole folder of a skill set (ADR 0059). It is appended to the
Workspace's record log under the purpose `skillset.revision`, signed by the publisher.
The format is permanent once a revision is shared. Changing it needs a new version byte
and new frozen vectors; version 1 stays readable.

All integers are unsigned big endian. Keys, record IDs, blob IDs and hashes are raw
32 bytes, not hexadecimal text. Text is exact UTF-8.

| Field | Bytes | Rule |
|---|---|---|
| magic | 5 | `CSKLS` |
| version | 1 | `0x01` |
| kind | 1 | `0x01` = revision; no other kind exists |
| author | 32 | The publisher's signing key. It must equal the record log's author. |
| nonce | 16 | Random. Makes two equal folders two distinct records. |
| skill set ID | 16 | The skill set's random 128-bit ID. |
| sent at | 8 | Unix milliseconds by the publisher's clock, at most `i64::MAX`. Author-asserted; shown, never trusted for ordering. |
| parent flag | 1 | `0`: first revision, nothing follows. `1`: the parent's 32-byte record ID follows. |
| parent | 0 or 32 | |
| closes count | 1 | At most 16. |
| closes | 32 each | Record IDs of other tips this revision closes, strictly ascending, none equal to the parent. |
| name length | 2 | Then the name: 1 to 80 Unicode scalar values, no control characters. |
| summary length | 2 | Then the summary: 0 to 280 Unicode scalar values, no control characters. |
| file count | 2 | 1 to 1,000. |
| files | | Strictly ascending by path bytes (no duplicates). Each file: |
| · path length | 1 | Then the path: 1 to 255 bytes, relative, `/`-separated, no empty, `.` or `..` component, no backslash, no control character (U+0000 to U+001F, U+007F to U+009F), no invisible format character (U+200C to U+200F, U+202A to U+202E, U+206A to U+206F, U+FEFF), no component equal to `.git` in any ASCII case, and not ending in `.cloudless-tmp`. |
| · blob ID | 32 | |
| · SHA-256 | 32 | Of the plaintext. |
| · size | 8 | At most 16 MiB (16,777,216). |
| · flags | 1 | Bit 0: executable. Every other bit must be 0. |

Further rules:

- The sizes of all files together are at most 64 MiB (67,108,864).
- No two paths collide once folded. The fold is ASCII only: each byte `0x41` to `0x5A`
  (`A` to `Z`) becomes that byte plus `0x20` (`a` to `z`), and every other byte stays as it
  is. It uses no Unicode table, so every build agrees on which revisions are valid. Two paths
  collide when:
  - they are equal once folded (`README.md` and `readme.md`);
  - one, folded, is a folder of the other, folded: equal to the other's bytes before one of
    its `/` (`a` and `a/b`, `A` and `a/b`); or
  - they share a folder that is equal once folded but spelled with different bytes (`x/A/y`
    and `x/a/z`).

  Such a revision is invalid (`paths_collide`), not merely unappliable. Names that differ only
  in non-ASCII case (`É.md` and `é.md`) or in Unicode normalization (NFC `é` and NFD `e` +
  U+0301) are valid in the format. A publisher refuses them before sending
  (`skillsets.paths_collide`, a local refusal): it folds each component with NFC, Unicode
  lowercase, then NFC again, as macOS would treat them as one name.
- One blob ID names one content: two files with the same blob ID have the same SHA-256 and
  size.
- The whole record is at most 262,144 bytes, the record log's canonical limit. With long
  paths this refuses a set before it reaches 1,000 files (1,000 files of 255-byte paths
  would need 329,000 bytes).
- No bytes follow the last file. Every field has one encoding, so `encode(decode(x)) == x`.

The `.git`, `.cloudless-tmp`, invisible-character and collision rules were added to
version 1 before any revision was shared, so they changed the format without a new version
byte: no revision was shared under the earlier rules. The collision fold was first Unicode
lowercase and is now ASCII only, so validity never depends on a toolchain's Unicode tables.
The frozen vectors are unchanged. A `.git` path, or a lookalike that HFS+ reads as `.git`
because it ignores the invisible characters, could otherwise plant a git configuration that
runs a command, and colliding paths could never be written on every supported file system.

Each limit has its own error in `backend/src/revision/codec.rs`, so a publisher sees which
one was reached. `backend/src/revision/tests.rs` freezes three literal vectors, built outside
the codec: a first revision, a child with a parent, two closed tips and a non-ASCII
name, and a revision whose paths differ only in non-ASCII case and normalization.

After authenticated opening, the Package also checks that the purpose is
`skillset.revision`, that the signer equals the author field, and that the author resolves
to a Person. An Agent's revision is quarantined (`revision_requires_person`). A revision
whose parent is unknown waits (`waiting_for_parent`); one whose parent belongs to another
skill set, or comes later in the Order Key order, is invalid (`invalid_parent`). The
revision number shown is the parent's number plus one; the first revision is 1.
