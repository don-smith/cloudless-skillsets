# Skill Sets

Skill Sets is a Cloudless Personal Package for sharing agent skills, scripts and assets with a Workspace. A skill set is an ordinary folder on your computer. Each person keeps their own copy in a folder of their choice, and the Package keeps the copies in step through signed revisions.

The Package identity is `team.cloudless.skillsets`. Before you ask an AI agent to change the Package, have it read [`AGENTS.md`](AGENTS.md).

## Status

This version has private skill sets. You add a skill set from a folder on your computer, and the page shows its README, its files and its settings. The skill set stays private to you. Sharing, publishing and joining skill sets come in later versions.

The page lists skill sets on the left. The selected skill set is on the right, with a status line, messages, and the README, Files, Revisions and Settings tabs:

- **README** renders `README.md` and lists the skills under `skills/<name>/SKILL.md`.
- **Files** lists every file that is not ignored. It marks scripts and possible secrets, and lists symbolic links (never followed) and paths that cannot be read.
- **Settings** has the **In-app Agent can use this skill set** switch and **Unmap folder**. Unmapping never deletes a file.

## Make a folder a skill set

A skill set folder needs two files at the top:

- `skillset.json`, with a `name` of 1 to 80 characters. It can also have a `description` and `ignore` patterns:

  ```json
  { "name": "MyFlow", "description": "A five-stage development lifecycle", "ignore": ["dist/", "*.tmp"] }
  ```

- `README.md`.

The Package always ignores `.git/`, `node_modules/`, `.DS_Store`, `*.log`, `.env` and `.env.*`. The `ignore` patterns use a subset of gitignore: `*`, `**`, a trailing `/` for folders, and a leading `!` to include a path again.

To add a skill set, select **+** in the Skill sets panel. Choose the folder with **Choose folder…**, or type its absolute path, then select **Preview**. The preview shows what the folder holds, or what is missing. A folder inside a git working tree needs a confirmation.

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

On Linux, `npm run build` includes the GTK3 folder chooser, so it needs the GTK3 development files. Use `npm run build:headless` to build without it; you then type folder paths. The macOS build uses the system folder chooser.

- `npm run validate` applies Package Admission's rules to the manifest and the UI contract.
- `npm run lint` also fails if `backend/src` names the Package identity (`npm run check:identity`).
- `npm test` runs the Backend, UI and script tests, and checks the vendored SDK, the exact dependency pins and the identity rule.
- `npm run build` builds the Backend and UI, assembles `dist/team.cloudless.skillsets/`, and validates and smoke-launches it.
- `npm run check:reidentify` copies the built Package, gives the copy another identity and display name, and validates it. Run it after `npm run build`.

## Install it on your computer

1. Run `npm run build`.
2. In Cloudless, add `dist/team.cloudless.skillsets/` as a Personal Package.
3. Open **Skill Sets**. The page shows "No skill sets yet" until you add one.

After a rebuild, select **Reload** on the Package page, or restart Cloudless.

## Where data is kept

The Package keeps its own records in a SQLite database, `skillsets.sqlite3`, in the Package Data Directory that Cloudless gives it: the skill sets, their folders, the Agent switch, and an index of each folder's files (path, hash, size, executable flag and possible secrets). The files of a skill set stay in the folder you chose. Unmapping a skill set or removing the Package never deletes that folder.

The Backend rescans a folder when the page opens or regains focus, every 30 seconds while the Package is active, and soon after the folder watcher reports a change.

## Authoring provenance

This project was generated with `npm run create:package` from a Cloudless checkout. `cloudless-authoring.json` records the template version, the protocol and UI host versions, and the checkout revision. The SDK source under `vendor/cloudless/` is a copy of that checkout's source; `npm run check:vendor` fails if a vendored file changes. There is no in-place SDK upgrade.

## License

MIT OR Apache-2.0. See [`LICENSE`](LICENSE).
