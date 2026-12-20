#!/usr/bin/env node
// Proves a re-identified copy of the built Package still passes Package Admission.
//
//   npm run build && npm run check:reidentify
//
// It copies `dist/<identity>/` to a temporary directory, rewrites the copy's manifest `identity`
// and `presentation.displayName`, rewrites the Port Contract identity in the copy's `ports.json`
// (the contract identity equals the Package identity) and the manifest's `portContract.sha256`,
// and runs `cloudless-package-validate directory --smoke` on the copy for this machine's target.
// The smoke launch starts the copy's Backend under the new identity, so a Backend that
// hard-coded its identity would fail here.
//
// The manifest is not covered by its own digests, so rewriting it leaves every other declared
// byte valid.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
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

/**
 * Rewrites a `ports.json` text for the copy: the contract whose identity is the original Package
 * identity takes the copy's identity. Returns the new bytes and their SHA-256. Refuses a document
 * without that contract, since the copy would then provide the original's contract.
 */
export function reidentifyPorts(text, { from, identity = COPY_IDENTITY }) {
  const document = JSON.parse(text);
  const own = (document.contracts ?? []).filter((contract) => contract.identity === from);
  if (own.length !== 1) throw new Error(`ports.json must declare exactly one contract ${from}; found ${own.length}`);
  own[0].identity = identity;
  const bytes = Buffer.from(`${JSON.stringify(document, null, 2)}\n`);
  return { bytes, sha256: createHash("sha256").update(bytes).digest("hex") };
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
    const original = JSON.parse(await readFile(manifestPath, "utf8"));
    const manifest = reidentify(original);
    if (manifest.portContract) {
      const portsPath = join(copy, manifest.portContract.path);
      const ports = reidentifyPorts(await readFile(portsPath, "utf8"), { from: original.identity, identity: manifest.identity });
      await writeFile(portsPath, ports.bytes, { mode: 0o600 });
      manifest.portContract = { ...manifest.portContract, sha256: ports.sha256 };
      process.stdout.write(`Rewrote the Port Contract identity to ${manifest.identity} (sha256 ${ports.sha256})\n`);
    }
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
