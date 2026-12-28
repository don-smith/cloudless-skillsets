# Skill Sets

Skill Sets is a Cloudless Personal Package for sharing agent skills, scripts and assets with a Workspace. A skill set is an ordinary folder on your computer. Each person keeps their own copy in a folder of their choice, and the Package keeps the copies in step through signed revisions.

The Package identity is `team.cloudless.skillsets`. Before you ask an AI agent to change the Package, have it read [`AGENTS.md`](AGENTS.md).

## Status

This version has private skill sets, and sharing, publishing and joining. You add a skill set from a folder on your computer, and the page shows its README, its files and its settings. A skill set is private to you until you share it.

- **Share** sends revision 1 of a skill set to everyone in the Workspace, signed with your key. Sharing can't be undone: Members keep every revision they receive.
- **Publish** sends a new revision with a one-line summary of at most 280 characters. You can publish only when your copy is based on the latest revision.
- **Join** takes a skill set another Member shared into an empty or new folder. You review the files first, with the scripts and possible secrets marked. Cloudless downloads every file, checks its SHA-256 hash, and writes it with its executable flag.
- **Revisions** lists every revision: its number, who published it, when it was sent, its summary, whether it changes scripts, and that it is signed.

Sharing needs the Workspace's key for skill set content. The person who created the Workspace makes that key when they install this Package once. Until then, the page says so, and the skill set stays private and keeps working for your agents. When a newer revision arrives, the Package compares your copy with the revision it is based on (paths, content and executable flags; ignored paths such as `.env` are not compared or touched):

- **Held.** Your copy has unpublished edits, so the revision waits. You can keep holding it, or apply it and overwrite your edits after confirming the list of what is lost.
- **Waiting for acknowledgement.** The change adds, removes or modifies a script, or changes an executable flag. A review lists every changed file, marks the scripts and shows possible secrets; the revision is applied once you acknowledge it. The acknowledgement is kept on this computer only.
- **Applied automatically** in every other case. Files are written atomically with their executable flags, and a file that changed while it was being applied is never overwritten.

You can publish only once the latest revision is applied.

Two people working offline can both publish from the same revision, and the history splits. Every computer chooses the same latest revision: of the revisions nothing builds on or closes (the tips), the one with the greatest Order Key. The page shows a **Split** badge and a message that names both publishers, and the Revisions tab shows the other branch indented. The other tip never changes your files: if your copy is based on it, the latest revision comes in like any other (held, waiting for acknowledgement or applied). Anyone on the latest revision can publish on top of it, which closes every other tip they know of and resolves the split. One revision closes at most 16 other tips, the newest ones; if there are more, the rest stay listed until someone publishes again. There is no merge: people agree on the result and edit the folder.

The revision record format is in [`backend/REVISION_FORMAT.md`](backend/REVISION_FORMAT.md).

The page lists skill sets on the left. The selected skill set is on the right, with a status line, messages, and the README, Skills, Files, Revisions and Settings tabs:

- **README** renders `README.md`.
- **Skills** lists each skill under `skills/<name>/SKILL.md`, with its name on the left and its description on the right.
- **Files** lists every file that is not ignored. It marks scripts and possible secrets, and lists symbolic links (never followed) and paths that cannot be read.

- **Revisions** lists the revisions of a shared skill set, newest first.
- **Settings** has the **In-app Agent can use this skill set** switch, **Unmap folder** and the sharing state; Share… and Publish… are at the top right. Unmapping never deletes a file.

Possible secrets are a hint, never a block. The check looks for well-known token prefixes (such as `ghp_`, `sk-` and `AKIA`), private key headers, and a long value assigned to a name ending in `KEY`, `TOKEN`, `SECRET` or `PASSWORD`. A quoted literal always counts. An unquoted value that reads as code does not: a call or an index such as `idempotencyKeyFor(stage)`, or a name such as `buildKey`, `config.apiKey` or `lookup_key_name`. A run of plain letters, such as a passphrase, still counts. So `API_KEY=abcdefghijklmnop1234` in a `.env` file is flagged, and `const key = idempotencyKeyFor(stage)` is not.

## Ports for agents

The Package provides the Port Contract `team.cloudless.skillsets` 1.1, in [`ports.json`](ports.json). Agents reach it through the in-app Agent (with the Skill Sets Ports enabled) or the External Gateway (`cdls`). Its `runtime.guide` explains how to use it.

| Port | Kind | What it does |
|---|---|---|
| `runtime.guide` | query | The guide for agents, in Markdown. |
| `skillset.list` | query | The skill sets: ID, name, private or shared, latest revision, and state (`in_step`, `edited`, `held`, `waiting_for_acknowledgement`, `applying`, `apply_failed`, `split`, `unmapped`, `joining`). Only a Person gets the folder path. |
| `skill.list` | query | The skills in mapped skill sets, filtered by `name` (exact, ignoring case) or `skillSetId`. A name found in several skill sets is returned once for each. |
| `skill.read` | query | A skill's `SKILL.md` and the files in its folder. |
| `file.read` | query | One UTF-8 text file, in pages of at most 96 KiB of JSON text. Binary files, ignored paths, paths outside the skill set and paths through symbolic links are refused. |
| `revision.list` | query | Revisions, newest first, 64 per page: number, publisher, time sent, summary, script changes, latest, tip, base and branch. |
| `revision.publish` | command | Publishes the mapped folder with a summary, under the same rules as the page. A Person only. |
| `skillset.share` | command | Shares a private skill set: its mapped folder becomes revision 1. Final. A Person only. |
| `revision.publication.cancel` | command | Cancels a share or publish not yet offered to the Workspace. A Person only. |
| `revision.review` | query | What the latest revision changes before it is applied here: changed files, scripts, possible secrets (line and label), the local edits it would replace, and the paths both change. No folder path and no overwrite token. Lists are bounded and say when they are cut. |
| `skillsets.changed` | event | Empty, live-only notice to list or read again. |

Who sees what:

- **An in-app Agent** sees only the skill sets with **In-app Agent can use this skill set** switched on, never sees a folder path, and cannot share, publish or cancel a publication (`skillsets.actor_unauthorized`).
- **A Person**, such as an agent using the External Gateway on this computer, sees every skill set on this Installation. A Person of another Installation is refused.

Files are read from the mapped folder as it is now, the same files that agents outside Cloudless see. A shared skill set that is not mapped on this computer has no files here: `skill.read`, `file.read`, `revision.publish`, `skillset.share` and `revision.review` refuse it with `skillsets.not_mapped`. Cloudless never runs a skill set's scripts.

The guide opens by sending each kind of agent to its own part:

- **An in-app Agent** reads skills one Port call at a time. When a skill says to run a script or command, it hands that step to you, with the exact command and where the skill is.
- **An external coding agent** (Claude Code, Codex and others) uses a skill set like any other skills. It gets the folder paths from `skillset.list` and links every `skills/<name>/` folder of the set into its harness's skill folder, under its own folder name, so `../<skill>/` references between the set's skills keep working. It links, never copies, so new revisions reach it. It never replaces an entry it didn't make, and checks the links again after a revision. Before linking, it checks every skill its harness already loads, plugin skills such as `<plugin>:<skill>` included, and asks you on a clash. These link rules apply whoever makes the links: the agent, you, or a skill set's own setup script. A script runs where its skill says: one that works on a repository runs in that repository, not in the skill set's folder. Its edits show as edited and hold incoming revisions. Publishing stays your decision.
- **Before you share a collection from outside Cloudless**, the guide's preparation pass has an external agent check the layout, the README, the frontmatter, references to folders that aren't skills or to paths outside the set, and the scripts against the guide's script guidelines. It proposes moves and fixes, and changes nothing until you agree.
- **Anyone who writes scripts for a skill set** reads the guide's "Scripts in a skill set": ten guidelines that keep scripts working on every Member's computer.
- **On a headless Installation**, which has no Skill Sets page, a revision that changes scripts waits for acknowledgement too. The guide gives the operator path: `skillset.review` and then `skillset.acknowledge`, sent with `cloudless-headless … package request`. These are Package requests, not Ports, so `cdls` cannot send them. Acknowledging stays your decision.

## Make a folder a skill set

Lay out a skill set like this. It is the layout coding agents expect, and the one Skill Sets reads. The Package page's **Configuration** tab shows it too.

```text
my-skill-set/
  README.md          what the set is for, and who it's for
  skillset.json      created for you when you add the folder (name, description)
  skills/
    <skill>/
      SKILL.md       one folder per skill
      scripts/       kept inside a skill
      references/
      assets/
```

- Keep references inside the set. A skill refers to its own files by paths relative to its own folder, such as `scripts/check.sh`, and may refer to another skill in the same set as `../<skill>/…`.
- Link every skill of the set under its own folder name: the link name must be the folder name. Coding agents load a skill set by linking each skill's folder into their own skills folder, and a `../<skill>/` path breaks when that skill isn't linked under its folder name.
- Never refer to a folder that isn't a skill, such as `_shared/`, or to anything outside the set. Files that several skills share belong in one skill that the others refer to with `../<skill>/…`, not in a support folder.
- Skill Sets reads skills only from `skills/<name>/SKILL.md`. When a folder has `SKILL.md` files anywhere else, such as `<name>/SKILL.md` at the top level, the skill set's page says how many it found (`.git` and ignored paths are never counted), and `skillset.list` reports `problem` as `skills_outside_layout` to agents.
- The skill file must be named `SKILL.md`, in capitals, because harnesses expect that name. Skill Sets does not read a `skill.md` or `Skill.md`. The page asks you to rename it, and `skillset.list` reports `problem` as `skill_md_case` to agents.
- A folder under `skills/` without a `SKILL.md` isn't a skill.
- Scripts run on every Member's computer. Keep them working there: need nothing installed, find a script's own files from its own location, never write into the skill set, use POSIX `sh` for Mac and Linux, and batch script changes, because everyone acknowledges them. The Configuration tab lists these, and the guide's "Scripts in a skill set" has all ten guidelines.
- If you bring skills you've used with a coding agent outside Cloudless, ask that agent to review them against the `runtime.guide` Port before you share them.

A skill set folder needs two files at the top:

- `skillset.json`, with a `name` of 1 to 80 characters. It can also have a `description` and `ignore` patterns:

  ```json
  { "name": "MyFlow", "description": "A five-stage development lifecycle", "ignore": ["dist/", "*.tmp"] }
  ```

- `README.md`.

The Package always ignores `.git/`, `node_modules/`, `.DS_Store`, `*.log`, `.env` and `.env.*`. The `ignore` patterns use a subset of gitignore: `*`, `**`, a trailing `/` for folders, and a leading `!` to include a path again. A leading `!` can include a default again, except `.git`: a `.git` file or folder, in any case, is always ignored, and `!` cannot undo that.

A shared file's path must also follow the revision format's rules. In short: at most 255 bytes; no backslash, control character or invisible formatting character; no `.git` component in any case; and no name ending in `.cloudless-tmp`. Two paths may not name the same file or folder on a case-insensitive file system. `backend/REVISION_FORMAT.md` gives the exact rules.

To add a skill set, select **+** in the Skill sets panel. Choose the folder with **Choose folder…**, or type its absolute path, then select **Preview**. The preview shows what the folder holds, or what is missing. A folder inside a git working tree needs a confirmation.

## Install

Install the latest release with one command:

```sh
curl -fsSL https://raw.githubusercontent.com/don-smith/cloudless-package-ci/main/install-package.sh | sh -s cloudless-skillsets
```

The script downloads the build for your computer (macOS on Apple silicon, or Linux on x86_64), checks it against the release's `SHA256SUMS`, and unzips it into `~/cloudless/desktop/packages/team.cloudless.skillsets/`. It asks before it creates that folder. Then, in Cloudless, install the Package from that folder. To update, run the command again and reload the Package in Cloudless.

On a headless Linux Host, add `--headless`: it installs the build without GTK into `~/cloudless/headless/packages/`. There is no **Choose folder…** button there; type folder paths instead.

To install without the script:

1. Download the zip for your computer from the [latest release](https://github.com/don-smith/cloudless-skillsets/releases/latest).
2. Unzip it into `~/cloudless/desktop/packages/`, which gives `~/cloudless/desktop/packages/team.cloudless.skillsets/`.
3. On macOS, clear the download quarantine, or Gatekeeper blocks the unsigned Backend when Cloudless starts it:

   ```sh
   xattr -dr com.apple.quarantine ~/cloudless/desktop/packages/team.cloudless.skillsets
   ```

4. In Cloudless, install the Package from that folder.

Releases are built by the shared [Cloudless Package CI](https://github.com/don-smith/cloudless-package-ci) workflow. To release, set the same version in `cloudless.package.json` and `package.json`, run the **Package** workflow on `main` from the Actions tab, then push a `v<version>` tag.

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
- `npm run check:reidentify` copies the built Package, gives the copy another identity and display name, rewrites the copy's Port Contract identity in `ports.json` and its digest in the manifest, and validates it. Run it after `npm run build`.

## Install a local build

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
