#!/usr/bin/env node
// Proves a re-identified copy of the built Package still passes Package Admission.
//
//   npm run build && npm run check:reidentify
//
// It copies `dist/<identity>/` to a temporary directory, rewrites the copy's manifest `identity`
// and `presentation.displayName`, and runs `cloudless-package-validate directory --smoke` on the
// copy for this machine's target. The smoke launch starts the copy's Backend under the new
// identity, so a Backend that hard-coded its identity would fail here.
//
// The manifest is not covered by its own digests, so rewriting it leaves every declared byte
// valid. When the Package gains `ports.json`, this check must also rewrite the contract identity
// and its digest.

import { spawnSync } from "node:child_process";
import { cp, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

import { exitCodeFor, failureReason, nativeTarget, selectTarget } from "./targets.mjs";

const projectRoot = dirname(dirname(fileURLToPath(import.meta.url)));

/** The identity and display name the copy runs under. */
export const COPY_IDENTITY = "org.example.reidentified-skillsets";
export const COPY_DISPLAY_NAME = "Re-identified Skill Sets";

/** Rewrites a parsed manifest for the copy, refusing a manifest already under the copy's identity. */
export function reidentify(manifest, { identity = COPY_IDENTITY, displayName = COPY_DISPLAY_NAME } = {}) {
  if (manifest.identity === identity) throw new Error(`the Package already uses ${identity}`);
  return { ...manifest, identity, presentation: { ...manifest.presentation, displayName } };
}

async function main() {
  const target = selectTarget({ native: nativeTarget({ cwd: projectRoot }) });
  const source = JSON.parse(await readFile(join(projectRoot, "cloudless.package.json"), "utf8"));
  const built = join(projectRoot, "dist", source.identity);
  const scratch = await mkdtemp(join(tmpdir(), "skillsets-reidentify-"));
  try {
    const copy = join(scratch, COPY_IDENTITY);
    await cp(built, copy, { recursive: true, preserveTimestamps: true }).catch((error) => {
      throw new Error(`no built Package at ${built}; run npm run build first (${error.code ?? error.message})`);
    });
    const manifestPath = join(copy, "cloudless.package.json");
    const manifest = reidentify(JSON.parse(await readFile(manifestPath, "utf8")));
    await writeFile(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, { mode: 0o600 });
    process.stdout.write(`Validating a copy re-identified as ${manifest.identity} (${manifest.presentation.displayName}) for ${target}\n`);
    const result = spawnSync(
      "cargo",
      [
        "run", "--quiet", "--locked", "-p", "cloudless-package-contract", "--bin", "cloudless-package-validate", "--",
        "directory", copy, "--target", target, "--smoke",
      ],
      { cwd: projectRoot, stdio: "inherit" },
    );
    if (result.error || result.status === null) throw new Error(`validator failed: ${failureReason(result)}`);
    process.exitCode = result.status;
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    await main();
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = exitCodeFor(error);
  }
}
