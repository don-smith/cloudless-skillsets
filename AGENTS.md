# Working on Skill Sets

This repository contains the standalone Cloudless Package `team.cloudless.skillsets`. Read this file before changing its contract, Backend, UI, persisted data, dependencies, or build output.

## What this Package does

Skill Sets shares agent skills, scripts and assets with a Workspace. A skill set is an ordinary folder on each person's computer. The Package maps a skill set to a folder, shows its README and files, and keeps the copies in step through signed revisions in the Workspace's record log, with the file contents as blobs. ADR 0059 in the Cloudless Documents Package (Context › decisions) is the design authority.

Rules that hold in every version:

- **Identity comes from the runtime.** The Backend reads its Package identity from `Initialization::package().identity` (see `backend/src/runtime.rs`). The Port Contract identity equals the Package identity. The router registers Ports under the fixed key `ports::OWN_CONTRACT`, because registration happens before the `initialize` frame; `ports::Provider` wraps the router and hands it each Port dispatch whose contract is the runtime Package identity, refusing any other as `package.unknown_port`. Serve `lib::backend()`, not `router()` directly. Never write the identity in `backend/src`: `npm run check:identity` fails, and `npm run check:reidentify` proves a re-identified copy still validates.
- **Folders belong to people.** Unmapping a skill set or removing the Package never deletes its folder. Never overwrite a file that changed after it was read.
- **Agents read; people publish.** An Agent never publishes a revision and never sees folder paths.
- **The revision format is permanent once shared.** Change it only with new frozen test vectors and a new format version.
- **Messages close with an X icon**, never a "Dismiss" button, and nothing uses a blue background.

## The system this Package joins

Cloudless is a local-first, peer-to-peer team workspace. A team can use one desktop application while Packages provide separate product capabilities.

The Cloudless Core Runtime owns authority and behavior shared by Packages:

- Installation identity;
- Workspace creation and selection;
- canonical Workspace membership;
- Package lifecycle; and
- implementations of declared Semantic Capabilities.

The Cloudless Shell owns desktop navigation and Package UI mounting. The Package Host admits Package bytes, starts Package Backends, routes declared requests, supplies Workspace context and data paths, and supervises Backend processes.

This Package owns its product domain. That includes its request schemas, domain rules, validation, records, migrations, projections, policy, Backend behavior, and UI. Keep product-specific behavior here rather than expecting a change to the Cloudless Core Runtime, Shell, or Package Host.

## Runtime path

A normal request follows this path:

```text
Package UI
  -> mount-scoped PackageClient
  -> Cloudless Package Host
  -> supervised Package Backend
  -> Package-owned behavior or data
  -> response through the same declared contract
```

`ui-contract.json` defines the requests that may cross this path. Treat it as the shared boundary between the UI and Backend. Change the contract before implementing a new request on either side.

Today the contract has `skillsets.list` (the skill sets this Installation knows), the `skillsets.changed` subscription (an empty event that tells the UI to list again), `skillsets.ui_state.get` and `skillsets.ui_state.put` (the remembered panel layout), and the private skill set operations: `skillset.preview` (check a folder and describe it, storing nothing; `newManifest` offers a suggested name when only `skillset.json`, and perhaps `README.md`, is missing), `skillset.create` (map a folder to a new private skill set, or to an unmapped one with `skillSetId`; for a new one, `name` and `description` make Cloudless create the missing `skillset.json`, and a short `README.md` if there is none, never replacing either), `skillset.get` (rescan, then the README, skills and problems, `outsideSkills`: how many `SKILL.md` files lie outside `skills/<name>/SKILL.md`, and `misnamedSkills`: how many files are named `SKILL.md` in another case, such as `skill.md`), `skillset.files` (the file index with script and possible-secret markers), `skillset.agent.set`, `skillset.unmap` (the files stay), and the `picker.choose` subscription (the native folder chooser; one event). The sharing operations are `skillset.share` and `skillset.publish` (capture the folder into a publication intent and return its operation ID), `skillset.publication.cancel` (only before the append is offered), `skillset.revisions` (the Revisions tab), `skillset.join.preview` (the review of files, scripts and possible secrets for an empty or new folder), `skillset.join` and `skillset.join.cancel`. Applying incoming revisions adds `skillset.review` (what the latest revision changes from the base, with scripts and possible secrets, and the local edits an overwrite would replace with their `editsToken`), `skillset.acknowledge`, `skillset.apply.overwrite` (only for a held revision, with the confirmed `editsToken`) and `skillset.apply.dismiss` (an apply that stopped). `skillsets.list` also returns skill sets that other Members shared (`sharing: "available"`), and `skillset.get` returns a `sharing` object with the latest revision, the base of this copy, a pending publication, a join in progress and a split (the other tips). `skillsets.list` marks a split history with `split`, and `skillset.revisions` marks each revision off the latest revision's line with `branch` (`other`, `merged` or `side`). It has one Backend per target, one bundled ESM UI entrypoint, one UI contract and no UI assets. It targets `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu`.

## Project map

| Path | Responsibility |
|---|---|
| `cloudless.package.json` | Declares Package identity, compatibility, Backend artifacts, UI artifacts, the UI contract, the Port Contract, assets, and required capabilities. |
| `ports.json` | The Port Contract `team.cloudless.skillsets` 1.1: closed request, response and event schemas for every Port. A minor version may only add Ports; never change an existing Port's schemas. |
| `ui-contract.json` | Contains closed JSON schemas for every UI request, response, subscription request, and event. |
| `backend/src/lib.rs` | Builds the router: lifecycle, request and subscription handlers, and error codes. |
| `backend/src/runtime.rs` | Holds the Package and contract identities the Host sent at run time. |
| `backend/src/store/` | Opens the SQLite database in the Package Data Directory and migrates it; `skill_sets.rs` holds skill sets, mappings and the file index; `sharing.rs` holds the sealed-record inbox, publication intents, revision blob owners and joins. |
| `backend/src/apply/` | Applying incoming revisions: `policy` (in step, held, needs acknowledgement or apply; a pure function), `drift` (path, hash and flag comparison, ignored paths left out), `executor` (the recorded plan, written atomically with the hash guard, adopted after a restart; a case-only rename or file⇄folder swap clears its own path, and a file of the person's own where a revision adds one stops it as `path_exists`) and `mod.rs` (assessment, the work-loop step, review, acknowledge, overwrite). |
| `backend/src/revision/` | The revision record: `codec` (the frozen binary format in `backend/REVISION_FORMAT.md`, strict decoding), `projection` (sealed-only inputs, signer and Person checks, parents and revision numbers) and `graph` (tips, the latest revision as the greatest tip, splits, branches, and what a publish closes: a pure function of the projected revisions). |
| `backend/src/sharing/` | The sharing worker and the operations on it: `mod.rs` (record-log session, author and blob listeners, the work loop), `publish.rs` (capture, put, append once with qualified replay and a generation fence, retain, release), `join.rs` (review, fetch, verify, write), `view.rs` (what the UI shows). |
| `backend/src/folder/` | The folder seam: `scan` (every file, hidden included, links listed and not followed, unreadable paths reported, SHA-256, executable flag), `ignore` (defaults plus the gitignore subset), `codec` (`write_atomic` that refuses a changed file and keeps or sets the mode), `mapping` (the guards), `watch` (hints only). |
| `backend/src/manifest/` | Validates `skillset.json`, requires `README.md`, and reads `SKILL.md` front matter into the skill index. `draft` builds the `skillset.json` and stub README Cloudless writes for a folder that has none, checked by the same rules; `suggested_name` offers the README's first heading or the folder name; `outside_skills` counts the indexed `SKILL.md` files outside `skills/<name>/SKILL.md`, which the page and the Ports' `skillset.list` (`problem: "skills_outside_layout"`) report; `misnamed_skills` counts files named `SKILL.md` in another case, such as `skill.md`, which are not read and are reported the same way (`problem: "skill_md_case"`, after `skills_outside_layout`). |
| `backend/src/secrets/` | The possible-secret patterns. A finding names a line and a label, never the value. An unquoted value that reads as code, such as `buildKey(parts)` or `config.apiKey`, is not a long-value finding; a quoted value always is. |
| `backend/src/scripts/` | The script classifier: executable, or an extension on the ADR 0059 list. |
| `backend/src/ports/` | The Ports: `mod.rs` (handlers per `PortActor`: an Agent sees only switched-on skill sets and no folder paths and cannot share, publish or cancel a publication; `revision.review` shows no folder path or overwrite token; a Person must be this Installation), `guide.md` (the `runtime.guide` text, including the script guidelines and the headless acknowledgement steps; its numbers come from the Backend's limits), `provider.rs` (maps the runtime contract identity onto the router's key), `text.rs` (bounds text by its JSON size so a Port value stays under 256 KiB). |
| `backend/src/service.rs` | What the UI operations do with folders and the store. Blocking; runs on the blocking pool. |
| `backend/src/worker.rs` | The background rescans: every 30 seconds, and after watcher hints. |
| `backend/src/picker.rs`, `backend/src/picker_helper.rs` | The native folder chooser: the Backend runs its own executable with `--skillsets-picker`, which opens the dialog before any async runtime starts. |
| `backend/migrations/` | One SQL file per schema version. Never edit a migration that has shipped; add a new one. |
| `backend/src/main.rs` | Starts the Backend through the vendored SDK. Keep it thin. |
| `backend/tests/` | Exercises Backend behavior through the SDK test harness, with no protocol frames. `tests/support/` scripts one Workspace (record log, blobs, principals) for any number of Installations; `two_installations.rs` shares, publishes and joins across two; `ports.rs` calls every Port per actor and checks each request and answer against `ports.json`. |
| `ui/src/index.ts` | Mounts the Package UI, with its SDK panel layout, and communicates through the supplied `PackageClient`. |
| `ui/src/configuration.ts` | The `settings` view (the manifest declares `"views": ["settings"]`), shown in the Package page's Configuration tab: the recommended skill set layout, the guidance on references between skills, and the main script guidelines. Read-only; it sends no requests. |
| `ui/src/styles.ts` | Holds this Package's CSS, adopted into the mount and removed on unmount. |
| `ui/src/markdown.ts` | Renders README Markdown with `markdown-it`, raw HTML off, links limited to http, https and relative. |
| `ui/src/text.ts` | The sentences for refusals and problems, and the Configuration page's text. |
| `ui/src/contract.generated.ts` | Generated request and response types. Regenerate it; never edit it. |
| `ui/src/index.test.ts` | Exercises UI behavior with the UI SDK's fake Package client. |
| `scripts/build-package.mjs`, `scripts/targets.mjs` | Build for this machine's native target only, and refuse any other. |
| `scripts/assemble-package.mjs` | Assembles final Backend, UI, contract, and manifest bytes into `dist/`, declaring only the built target's Backend. |
| `scripts/check-identity.mjs` | Fails when `backend/src` names the Package identity. |
| `scripts/check-exact-pins.mjs` | Fails unless every direct dependency and the Rust toolchain are pinned exactly. |
| `scripts/reidentify-check.mjs` | Validates a copy of `dist/` re-identified under another identity and display name, with its Port Contract identity and digest rewritten to match. |
| `scripts/validate-dist.mjs` | Applies Package Admission's rules to `dist/` and smoke-launches the Backend. |
| `scripts/verify-vendor.mjs` | Fails when a vendored SDK file no longer matches recorded provenance. |
| `vendor/cloudless/` | Contains the generated copies of the Package Process Protocol and SDK source used by this project. |
| `cloudless-authoring.json` | Records template, protocol, UI host, SDK provenance, and request namespace information. |
| `Cargo.lock` and `package-lock.json` | Lock this project's Rust and JavaScript dependency graphs. Commit both. |
| `dist/` | Generated Package Directory output. Never edit it by hand. |

The root Cargo and npm workspaces belong to this Package project. This project must build without a Cloudless checkout path.

## Design rules

### Start with the contract

For each product operation:

1. Give it a lowercase dotted name in `ui-contract.json`.
2. Define separate, closed request and response schemas.
3. Add Backend behavior and tests.
4. Add UI behavior and tests.
5. Build and inspect the final Package Directory.

Use IDs for stable domain choices and labels for presentation. Reject unknown fields where the contract allows. Version persisted schemas and plan migrations before changing stored records.

Do not add a request that bypasses the product model merely because it is convenient for the UI. Prefer a small operation that states user intent and lets the Backend enforce invariants.

### Keep domain behavior in the Backend

The Backend should own:

- domain rules and calculations;
- validation at trust boundaries;
- random seed or identifier creation when those values affect product meaning;
- persisted records and schema migrations;
- save-time verification and regeneration; and
- background work that must outlive a visible UI mount.

Prefer deterministic pure functions for rules that can be expressed that way. Test them with independent examples, invalid inputs, and boundary values.

When generated output includes a seed, revision, mode, or other value that is meant to affect the result, test the result itself. Use fixed inputs at the pure behavior seam and prove both directions: equal inputs produce equal output, and selected unequal inputs produce unequal output. A test is wrong if only metadata changes while the meaningful output stays fixed.


### Local state

Local state lives in one SQLite database, `skillsets.sqlite3`, opened by `store::Store`. `PRAGMA user_version` records the schema version. `store/migration.rs` applies each missing migration from `backend/migrations/` inside one `IMMEDIATE` transaction, and refuses a database written by a newer version with `skillsets.storage_unsupported`. To change the schema, add `000N_<name>.sql`, append it to `MIGRATIONS`, raise `LATEST_SCHEMA_VERSION`, and test the upgrade from the previous version. The schema is at version 4: `0003_sharing.sql` adds the shared-record inbox, publication intents, revision blob owners, joins and each mapping's base revision; `0004_applying.sql` adds this Installation's acknowledgements and the apply of each skill set (target revision and, once writing, the recorded plan). Content captured for a publication is copied to `content/sha256/<sha256>` in the Package Data Directory until the publication completes.

The Backend receives its Package Data Directory at activation, as `Activation::data_directory()`. Use that supplied path. Do not hard-code an application-data path, inspect Cloudless databases, or store Package records in the project directory.

A Package Data Directory belongs to one Package Identity, Workspace, and Installation. Data is not global across Workspaces. Cloudless does not inspect, migrate, back up, delete, synchronize, or share Package-owned files for you.

Keep lifecycle operations bounded. The vendored SDK handles the Package Process Protocol and control-frame machinery: build a `Router`, register typed handlers, and let the activation hook produce the state those handlers share. Do not hand-write protocol frames.

For confirmed setup, require selected process 1.1 and use `subscribe_confirmed`, or
`PortClientV3::live_query_confirmed` or `subscribe_event_confirmed`. An enqueue-only
subscription does not prove the listener is ready. A Provider subscription handler
must register its listener and initialize change filters before returning its
receiver. The SDK sends requested ready after that return, before values. Preserve
1.0 compatibility and refuse unsupported confirmation without a fake ready.

### Validate before you build

`npm run validate` applies Package Admission's manifest and UI contract rules to this project and prints the host's verdict, with the rule that failed and where. Run it after every contract or manifest change, before building. `npm run build` assembles `dist/` and then runs the same rules against the assembled Package Directory, with a Backend smoke launch.

### Blocking work and cancellation

Backend handlers run on an async runtime. Anything that blocks — a file read or write, SQLite, hashing, a directory walk — goes inside `ctx.blocking(...)`, which moves it off that runtime and hands the closure a cancellation token.

The host cancels a request, and the SDK cancels its token, when the caller cancels, when the request's deadline passes, and when the Package is suspended or disposed. Long work checks `cancel.is_cancelled()` and returns early. A handler that blocks the runtime freezes every other request, including the host's health checks.

### Errors

A Package error code is namespaced and stable: `skillsets.storage_failed`, not "error" and not a sentence. It reaches the Package UI unchanged, with `retryable` and bounded `details`, so the UI can tell "try again" from "this cannot work".

Mark an error `retryable` only when repeating the same request may succeed. Invalid input is not retryable; a failed write may be.

The SDK owns the codes that are not about this product: `package.not_active`, `package.unknown_operation`, `package.unknown_subscription`, `package.invalid_payload`, `package.blocking_task_failed`, and `cancelled`. Do not redefine them.

### Testing the Backend without frames

`backend/tests/` drives the Backend through `cloudless_package_sdk::testing::{HarnessBuilder, Harness}`: activate, request, subscribe, suspend, recover, dispose, shutdown — with a real temporary Package Data Directory and no hand-built frames. `assert_router_matches_contract` proves the router and `ui-contract.json` declare the same operations, so a contract change without a handler fails the tests.

### Typed UI requests

The UI calls `typedPackageClient<PackageContract>(context.client)`, whose types come from `ui-contract.json` through `cloudless-contract-types`. Change the contract first, then run `npm run contract-types --workspace generated-package-ui` to regenerate `ui/src/contract.generated.ts` and commit it. `npm run typecheck` fails when the committed types are stale, and the UI cannot name an operation or build a payload the contract does not describe.

Adopt Package CSS with `adoptPackageStyles(context.root, ...)` and drop it in the unmount. Present a failure with `describePackageError(error)`, and ignore an aborted request with `isAbortError(error)`.

### Panels and remembered UI state

The page follows layout A from the Skill Sets prototype: one left panel, Skill sets (panel ID `skill-sets`), beside a main view with the selected skill set's header, a message area, and the README, Skills, Files, Revisions and Settings tabs. When there are no skill sets, the main view shows "No skill sets yet". Use only the Cloudless theme tokens for color.

The UI lays out the left panel beside the main view with the UI SDK's `createPanelLayout`, styled by `installPackageUiKit`. Every Package panel collapses to a strip, expands on a strip click, resizes by pointer and keyboard, and overlays the main view in a narrow frame. Add panels with more `PanelSpec` entries rather than writing your own resize or collapse code.

The layout is plain data the Package owns. `createRememberedState` saves it, debounced and size-bounded, through `skillsets.ui_state.put`, and the UI restores it from `skillsets.ui_state.get` after mount. The Backend keeps that state in activation memory only, so it survives a Package switch but not a restart. To remember more, such as a selection, add an optional field to `uiState` in `ui-contract.json` and to `UiState` in the Backend. A non-null `context.links.initialTarget` still wins over a remembered selection. Read the vendored UI SDK README for the panel, remembered-state and inline copy link APIs.

### Keep the UI mount-scoped

Export `mount(context)` from the ESM entrypoint and return an idempotent unmount function.

Use `context.root` for rendered content and `context.client` for Package requests. Clean up listeners, subscriptions, timers, and DOM nodes during unmount. Present loading and request failures explicitly.

The UI should own interaction and presentation, not durable product authority. Do not calculate canonical records in the UI. The UI runs in a sandboxed frame, so Tauri is unreachable, browser storage and the network are unavailable, and the Shell-owned DOM is out of reach; `context.client` and the optional SDK navigation interfaces are the supported ways out.

Use semantic controls and accessible names. Mark purely decorative content outside the accessibility tree. Test behavior through user-visible state and PackageClient requests rather than internal function calls.

### Internal Links

The vendored UI SDK describes mount contract 4. `context.package.tier` is Host-derived admission, not source kind: a local Team override remains Team. Feature-detect optional `context.links`; its absence does not prevent ordinary mounting.

Keep resource paths stable and Package-owned. Reserve the first `_` segment for Shell About and Configuration. Use full IDs, not names. Read the vendored UI SDK README before adopting its parser, Markdown copy helpers, or linking API. A navigation handler observes cancellation, suppresses remembered selection when `initialTarget` exists, and completes on committed presentation rather than remote-content arrival. Report the current resource or null; never preflight rendered links. The Shell supplies copy identity/tier and owns the clipboard. No manifest target registry or new Port is needed.

### Treat P2P and capabilities as explicit dependencies

Cloudless is a P2P application, but that does not make Package records synchronized. Do not open direct peer connections or assume access to Core Runtime transport, identities, keys, membership state, databases, or secrets.

A Package uses Cloudless-owned authority only through versioned Semantic Capabilities declared in `cloudless.package.json` and granted by the host. The manifest declares `cloudless.workspace-context` 1.0, `cloudless.principals` 1.1, `cloudless.signing` 1.0, `cloudless.synchronization.immutable-record-log` 1.1 and `cloudless.synchronization.blobs` 1.1, for sharing and publishing revisions. Define the behavior and failure cases before using a capability.

Because the manifest declares capabilities, the validator's smoke launch starts the Backend but does not activate it. The Backend tests in `backend/tests/` cover activation.

Package source, trust, Workspace enablement, synchronization, sharing, networking, and collaboration are separate decisions. A local registration provides none of them automatically.

## Artifact rules

`npm run build` creates `dist/team.cloudless.skillsets/`. That Package Directory is the unit Cloudless validates and runs. The assembler writes final sizes and lowercase SHA-256 digests after copying the final files.

Do not edit `dist/` after assembly. Any byte change makes the manifest declaration stale.

The source manifest declares one placeholder Backend per supported target. `npm run build` builds for this machine only, and the assembled manifest declares only that target's Backend. The assembler copies that Backend executable, `ui/dist/index.js`, `ui-contract.json` and `ports.json`, and fills in `portContract.sha256`. The manifest declares no assets. Keep the UI inside the single ESM bundle unless the product needs a different artifact shape.

If you add UI assets, another Backend, or another target platform, update all of the following together:

- `cloudless.package.json`;
- `scripts/assemble-package.mjs`;
- build dependencies and commands; and
- tests that verify final paths, permissions, sizes, and digests.

Do not add this project to the Cloudless Cargo or npm workspaces. Do not edit Cloudless application Package metadata for an installation-local Package.

## Vendored SDK policy

The source under `vendor/cloudless/` was copied from the Cloudless checkout that created this project. It makes the project independent of that checkout.

Treat vendored SDK files as external infrastructure. Do not modify them to implement Package behavior or to work around a contract mistake. Change Package code first. If an SDK defect blocks correct implementation, report the exact defect and the smallest upstream change needed.

`cloudless-authoring.json` records which checkout the copy came from — `sdkRevision`, `sdkRevisionDirty` — and a digest of every vendored tree. `npm run check:vendor` recomputes those digests as part of `npm test`, so a failure there means a vendored file was edited: restore it rather than weakening the check. From a Cloudless checkout, `npm run create:package -- --vendor-report <project>` reports which trees differ from that checkout, and changes nothing.

There is no supported in-place SDK upgrade yet. Cloudless SDK fixes do not arrive in this repository automatically. Preserve source notices, license metadata, relative dependency paths, and `cloudless-authoring.json` provenance.

## Security model

A Package Backend runs with the current user's ambient filesystem, network, and process authority. Process supervision is a recovery boundary, not a sandbox. Avoid unnecessary dependencies and operating-system access. Validate paths and untrusted input.

A Package UI runs in a sandboxed frame with an opaque origin. Tauri is unreachable, the Shell's DOM and storage are unreachable, and the frame's own policy denies network requests, nested frames, form navigation, and inline code. Treat the mount root and PackageClient as the supported interface. Frame isolation separates realms, not threads: a UI that blocks its thread freezes the Shell.

Review both Backend and UI dependencies before shipping or registering the Package.

## Working method for agents

Before editing:

1. Read `cloudless.package.json`, `ui-contract.json`, and `cloudless-authoring.json`.
2. Read the relevant Backend and UI tests.
3. Read the local SDK README for any interface you will use.
4. State the product behavior, ownership boundary, files to change, and tests to add.
5. Confirm whether the artifact shape or declared capabilities must change.

While editing:

- work only in this Package project;
- keep the contract, Backend, UI, and tests aligned;
- write a failing behavior test before production behavior when the seam is testable;
- use real temporary directories for persistence tests;
- keep lockfile changes deliberate; and
- do not weaken schemas, tests, permissions, or digest checks to make a build pass.

Before reporting completion, run:

```sh
npm run validate
npm run typecheck
npm run lint
npm test
npm run build
npm run check:reidentify
```

`npm run lint` already runs `cargo fmt --all --check`, `cargo clippy` and `npm run check:identity`. `npm run check:reidentify` needs the output of `npm run build`.

Then inspect `dist/team.cloudless.skillsets/` and report:

- which behavior changed;
- which contract operations changed;
- which persisted schema or migration changed;
- whether capabilities or artifact shape changed;
- the tests and checks that passed; and
- any remaining runtime or manual verification.

Do not claim synchronization, team sharing, sandboxing, another target platform, or compatibility beyond what the manifest and tests prove.
