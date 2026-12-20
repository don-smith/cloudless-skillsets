#!/usr/bin/env node
// Builds the Package Directory for this machine's native target.
//
//   npm run build                      # the native target
//   npm run build -- --target <triple> # the same, refusing any other target
//   npm run build:headless             # Linux without the GTK folder chooser
//
// The Linux desktop build enables the `linux-desktop-picker` feature, which needs GTK3
// development files. `CLOUDLESS_HEADLESS_BUILD=1` builds without it; the typed folder path still
// works there. The macOS build always has its AppKit chooser.
//
// The target is checked before Cargo runs or dist/ is touched. Cargo builds with an explicit
// `--target`, so a `CARGO_BUILD_TARGET` or `build.target` setting cannot leave a stale binary
// where the assembler reads.

import { spawnSync } from "node:child_process";
import { dirname } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

import { assemblePackage } from "./assemble-package.mjs";
import { exitCodeFor, failureReason, nativeTarget, parseTargetArgs, selectTarget } from "./targets.mjs";

const projectRoot = dirname(dirname(fileURLToPath(import.meta.url)));

function run(command, args) {
  const result = spawnSync(command, args, { cwd: projectRoot, stdio: "inherit", shell: false });
  if (result.error || result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed: ${failureReason(result)}`);
  }
}

try {
  const requested = parseTargetArgs(process.argv.slice(2));
  const native = nativeTarget({ cwd: projectRoot });
  const target = selectTarget({ requested, native });
  process.stdout.write(`Building the Package for ${target}\n`);
  const picker = target === "x86_64-unknown-linux-gnu" && process.env.CLOUDLESS_HEADLESS_BUILD !== "1";
  run("cargo", ["build", "--release", "--locked", "--target", target, ...(picker ? ["--features", "linux-desktop-picker"] : [])]);
  run("npm", ["--workspace", "generated-package-ui", "run", "build"]);
  await assemblePackage({ projectRoot, target, native });
  run("node", ["scripts/validate-dist.mjs", "--target", target]);
} catch (error) {
  process.stderr.write(`${error.message}\n`);
  process.exitCode = exitCodeFor(error);
}
