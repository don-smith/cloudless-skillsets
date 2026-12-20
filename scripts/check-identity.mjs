#!/usr/bin/env node
// Fails when the Backend source names this Package's identity.
//
// The Backend learns its identity from the Host at run time (`Initialization::package().identity`),
// so a copy of this Package re-identified under another identity runs unchanged. A literal
// identity in `backend/src` would silently break that copy. The identity is read from the source
// manifest, so this check never needs editing when the identity changes.

import { readFile, readdir } from "node:fs/promises";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const projectRoot = dirname(dirname(fileURLToPath(import.meta.url)));

/** Every `path:line` under `directory` whose text contains `identity`. */
export async function findIdentityLiterals(directory, identity) {
  const found = [];
  for (const entry of (await readdir(directory, { recursive: true, withFileTypes: true })).sort((a, b) =>
    join(a.parentPath, a.name).localeCompare(join(b.parentPath, b.name)),
  )) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name);
    const lines = (await readFile(path, "utf8")).split("\n");
    lines.forEach((line, index) => {
      if (line.includes(identity)) found.push(`${relative(projectRoot, path)}:${index + 1}`);
    });
  }
  return found;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { identity } = JSON.parse(await readFile(join(projectRoot, "cloudless.package.json"), "utf8"));
  const found = await findIdentityLiterals(join(projectRoot, "backend/src"), identity);
  if (found.length > 0) {
    process.stderr.write(
      `backend/src names the Package identity ${identity}; take it from Initialization instead:\n${found.map((at) => `  ${at}\n`).join("")}`,
    );
    process.exitCode = 1;
  } else {
    process.stdout.write(`backend/src does not name ${identity}.\n`);
  }
}
