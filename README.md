# Skill Sets

Skill Sets is a Cloudless Personal Package for sharing agent skills, scripts and assets with a Workspace. A skill set is an ordinary folder on your computer. Each person keeps their own copy in a folder of their choice, and the Package keeps the copies in step through signed revisions.

The Package identity is `team.cloudless.skillsets`. Before you ask an AI agent to change the Package, have it read [`AGENTS.md`](AGENTS.md).

## Status

This is the first version: an installable Package with an empty page. The page uses the agreed layout: skill sets in a list on the left, and the selected skill set on the right with a header, a message area and the README, Files, Revisions and Settings tabs. Creating, sharing, publishing and joining skill sets come in later versions.

## Requirements

- Node.js and npm.
- Rust 1.99.1. `rust-toolchain.toml` selects it when you use rustup.
- A supported machine: macOS on Apple silicon (`aarch64-apple-darwin`) or Linux on x86-64 (`x86_64-unknown-linux-gnu`). The build makes the Backend for the machine it runs on. It does not cross-compile.

## Build and check

Run these commands from this project:

```sh
npm ci
npm run validate
npm run typecheck
npm run lint
npm test
npm run build
npm run check:reidentify
```

- `npm run validate` applies Package Admission's rules to the manifest and the UI contract.
- `npm run lint` also fails if `backend/src` names the Package identity (`npm run check:identity`).
- `npm test` runs the Backend, UI and script tests, and checks the vendored SDK, the exact dependency pins and the identity rule.
- `npm run build` builds the Backend and UI, assembles `dist/team.cloudless.skillsets/`, and validates and smoke-launches it.
- `npm run check:reidentify` copies the built Package, gives the copy another identity and display name, and validates it. Run it after `npm run build`.

## Install it on your computer

1. Run `npm run build`.
2. In Cloudless, add `dist/team.cloudless.skillsets/` as a Personal Package.
3. Open **Skill Sets**. The page shows "No skill sets yet".

After a rebuild, select **Reload** on the Package page, or restart Cloudless.

## Where data is kept

The Package keeps its own records in a SQLite database, `skillsets.sqlite3`, in the Package Data Directory that Cloudless gives it. The files of a skill set stay in the folder you chose. Removing the Package never deletes that folder.

## Authoring provenance

This project was generated with `npm run create:package` from a Cloudless checkout. `cloudless-authoring.json` records the template version, the protocol and UI host versions, and the checkout revision. The SDK source under `vendor/cloudless/` is a copy of that checkout's source; `npm run check:vendor` fails if a vendored file changes. There is no in-place SDK upgrade.

## License

MIT OR Apache-2.0. See [`LICENSE`](LICENSE).
