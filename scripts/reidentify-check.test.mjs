import assert from "node:assert/strict";
import test from "node:test";

import { COPY_DISPLAY_NAME, COPY_IDENTITY, reidentify } from "./reidentify-check.mjs";

const manifest = {
  identity: "team.example.original",
  presentation: { displayName: "Original", description: "Kept." },
  backends: [{ target: "x86_64-unknown-linux-gnu", path: "backend/b", size: 1, sha256: "a".repeat(64) }],
};

test("rewrites only the identity and display name", () => {
  const copy = reidentify(manifest);
  assert.equal(copy.identity, COPY_IDENTITY);
  assert.equal(copy.presentation.displayName, COPY_DISPLAY_NAME);
  assert.equal(copy.presentation.description, "Kept.");
  assert.deepEqual(copy.backends, manifest.backends);
  assert.equal(manifest.identity, "team.example.original", "the source manifest is unchanged");
});

test("refuses a manifest that already uses the copy's identity", () => {
  assert.throws(() => reidentify({ ...manifest, identity: COPY_IDENTITY }), /already uses/);
});
