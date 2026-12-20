#!/usr/bin/env node
// Fails unless every direct dependency is pinned to one exact version and the Rust toolchain is
// pinned in both rust-toolchain.toml and Cargo.toml.
//
// Rust: `[workspace.dependencies]` entries carry an `=x.y.z` version; crate manifests use
// `.workspace = true` or a `path`. npm: versions are exact, or `file:` for the vendored SDK.

import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const problems = [];

function tables(text) {
  const result = new Map();
  let current = null;
  for (const raw of text.split("\n")) {
    const line = raw.replace(/#.*$/, "").trim();
    if (line === "") continue;
    const header = /^\[([^\]]+)\]$/.exec(line);
    if (header) {
      current = header[1].trim();
      result.set(current, result.get(current) ?? []);
    } else if (current !== null) {
      result.get(current).push(line);
    }
  }
  return result;
}

const root = tables(read("../Cargo.toml"));
for (const line of root.get("workspace.dependencies") ?? []) {
  if (!/^[\w-]+ = (?:"=\d[^"]*"|\{ *version = "=\d[^"]*".*\})$/.test(line)) {
    problems.push(`Cargo.toml [workspace.dependencies]: not an exact pin: ${line}`);
  }
}
for (const [name, lines] of tables(read("../backend/Cargo.toml"))) {
  if (!/(?:^|-)dependencies$/.test(name)) continue;
  for (const line of lines) {
    if (!/^[\w-]+(?:\.workspace = true| = \{ *path = "[^"]+".*\})$/.test(line)) {
      problems.push(`backend/Cargo.toml [${name}]: use a workspace or path dependency: ${line}`);
    }
  }
}
for (const path of ["../package.json", "../ui/package.json"]) {
  const manifest = JSON.parse(read(path));
  for (const section of ["dependencies", "devDependencies"]) {
    for (const [name, version] of Object.entries(manifest[section] ?? {})) {
      if (!/^(?:\d+\.\d+\.\d+(?:-[\w.-]+)?|file:.+)$/.test(version)) {
        problems.push(`${path.slice(3)} ${section}: not an exact pin: ${name}@${version}`);
      }
    }
  }
}
const channel = /^channel = "([^"]+)"$/m.exec(read("../rust-toolchain.toml"))?.[1];
const rustVersion = /^rust-version = "([^"]+)"$/m.exec(read("../Cargo.toml"))?.[1];
if (channel === undefined || !/^\d+\.\d+\.\d+$/.test(channel)) problems.push("rust-toolchain.toml: pin an exact channel");
if (channel !== rustVersion) problems.push(`Cargo.toml rust-version ${rustVersion} differs from the toolchain ${channel}`);

if (problems.length > 0) {
  process.stderr.write(`${problems.join("\n")}\n`);
  process.exitCode = 1;
} else {
  process.stdout.write("Exact direct dependency and toolchain pins match.\n");
}
