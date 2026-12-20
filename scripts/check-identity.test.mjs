import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { findIdentityLiterals } from "./check-identity.mjs";

test("finds the identity in any file under the directory, with its line", async () => {
  const root = await mkdtemp(join(tmpdir(), "skillsets-identity-test-"));
  try {
    await mkdir(join(root, "nested"), { recursive: true });
    await writeFile(join(root, "clean.rs"), "const NAMESPACE: &str = \"example\";\n");
    await writeFile(join(root, "nested/leak.rs"), "// fine\nconst ID: &str = \"team.example.package\";\n");
    const found = await findIdentityLiterals(root, "team.example.package");
    assert.equal(found.length, 1);
    assert.match(found[0], /nested\/leak\.rs:2$/);
    assert.deepEqual(await findIdentityLiterals(root, "team.example.other"), []);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
