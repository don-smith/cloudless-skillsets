import assert from "node:assert/strict";
import test from "node:test";

import { createHash } from "node:crypto";

import { COPY_DISPLAY_NAME, COPY_IDENTITY, reidentify, reidentifyPorts } from "./reidentify-check.mjs";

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

const ports = JSON.stringify({
  schemaVersion: 1,
  $defs: {},
  contracts: [
    { identity: "team.example.original", major: 1, minor: 0, description: "Own.", ports: [] },
    { identity: "team.example.other", major: 1, minor: 0, description: "Kept.", ports: [] },
  ],
});

test("rewrites the own Port Contract identity and returns the new digest", () => {
  const { bytes, sha256 } = reidentifyPorts(ports, { from: "team.example.original" });
  const document = JSON.parse(bytes.toString("utf8"));
  assert.equal(document.contracts[0].identity, COPY_IDENTITY);
  assert.equal(document.contracts[1].identity, "team.example.other");
  assert.equal(sha256, createHash("sha256").update(bytes).digest("hex"));
  assert.ok(!bytes.toString("utf8").includes("team.example.original"));
});

test("refuses ports.json without the Package's own contract", () => {
  assert.throws(() => reidentifyPorts(ports, { from: "team.example.missing" }), /exactly one contract/);
});
