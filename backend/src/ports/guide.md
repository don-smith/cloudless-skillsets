# Skill Sets guide

## Which part to read

Read "What a skill set is" first. Then read only the part for you:

- **An in-app Agent** runs inside Cloudless. It has no shell and sees no paths. Read "Find a skill", "Read a skill" and "For an in-app Agent: scripts and commands".
- **An external coding agent**, such as Claude Code or Codex, reaches these Ports with `cdls` on the person's computer. It has a filesystem and a shell. Read "For an external coding agent: install a skill set in your harness". When the person asks you to review a skill collection before they share it, also read "Prepare a skill collection used outside Cloudless".
- **Anyone who writes or reviews a skill set's scripts**, an agent or a person, reads "Scripts in a skill set".

All agents can read "Revisions and publishing" and "Changes". An agent that manages a headless Installation also reads "Script changes on a headless Installation".

## What a skill set is

A skill set is a folder of agent skills, scripts and assets on this computer. Each skill set has an ID, a name and a `README.md`. A skill is a folder `skills/<name>/` with a `SKILL.md`, whose frontmatter gives the skill's `name` and `description`. A skill keeps its scripts, references and assets inside its own folder. A skill may also refer to another skill in the same skill set as `../<skill>/…`, such as `../myflow/scripts/run.mjs`.

A skill set is private to this Installation, or shared with the Workspace. A shared skill set has numbered revisions. Each Person maps it to a folder on their own computer.

If you are an in-app Agent, you see only the skill sets your Person switched on for you. You never see folder paths. A Person sees every skill set on this Installation.

## Find a skill

1. Call `skill.list` with `name` to find a skill by its name. The match is exact and ignores case. Call it without `name` to list every skill you can see.
2. Each result gives the skill set ID and name, the skill's name and description, and its `path`, such as `skills/plan`.
3. Call `skillset.list` to see the skill sets themselves and their state.

An empty `skill.list`, or one missing skills you expected, for a skill set that is mapped here may mean that its folder uses an outside layout: its skills are not in `skills/<name>/SKILL.md`, such as `<name>/SKILL.md` at the top level. Skill Sets reads only `skills/<name>/SKILL.md`. `skillset.list` then reports `problem` as `skills_outside_layout` for that skill set. A skill file named in the wrong case, such as `skill.md` or `Skill.md`, is not read either, because harnesses expect `SKILL.md`. `skillset.list` then reports `problem` as `skill_md_case` (when no skill is outside the layout). Either value is the cue to offer the person the preparation pass in "Prepare a skill collection used outside Cloudless". An in-app Agent tells the person instead.

### When several skill sets have the same skill

`skill.list` returns every match. If more than one skill set has a skill with the name you want, ask the person which skill set to use. Show them the skill set names and the descriptions. Never pick one yourself. One skill set never extends or replaces another.

## Read a skill

1. Call `skill.read` with the `skillSetId` and the skill's `path`. It returns the `SKILL.md` text and the files in the skill's folder.
2. Call `file.read` with the `skillSetId` and a file's `path` to read any other text file of the skill set. Paths are relative to the skill set's folder, such as `skills/plan/reference.md`. When a skill refers to another skill as `../<skill>/x`, read `skills/<skill>/x`. `file.read` refuses any path with `..` in it.
3. `file.read` returns at most about {page_kib} KiB per call. When `nextOffset` is not null, call again with `offset` set to it. Stop when `nextOffset` is null. If `sha256` changes between pages, the file changed: start again from offset 0.

You read the files as the folder holds them now. These are the same files that agents outside Cloudless see in that folder.

`file.read` refuses:

- a binary or non-UTF-8 file (`skillsets.file_not_text`);
- a file larger than {max_file_mib} MiB (`skillsets.file_too_large`);
- a path outside the skill set, through a symbolic link, or one the skill set ignores, such as `.git/`, `node_modules/` or `.env` (`skillsets.path_refused`).

A shared skill set that is not mapped to a folder on this computer has no files here. `skill.read` and `file.read` refuse it with `skillsets.not_mapped`. Ask the person to map it on the Skill Sets page.

## For an in-app Agent: scripts and commands

Cloudless does not run scripts, and you cannot run them. `skill.read` and `file.read` mark scripts with `script: true`.

When a skill tells you to run a script or a command, do not try to run it. Hand that step to the person:

1. Tell them that you cannot run it.
2. Give them the exact command, as the skill gives it.
3. Tell them where the skill is: the skill set name and the skill's location as the skill gives it, such as `skills/plan/scripts/check.sh` in the skill set "Kit".
4. Ask them to tell you the result, then continue.

Never invent a path. You never see where the folder is on the person's computer, so do not guess one.

## For an external coding agent: install a skill set in your harness

Use a skill set the way you use any skills: your harness loads them from its own skill folder and reads them when it needs them. Do not read the skills one Port call at a time with `skill.read` and `file.read`.

### Find the folders

Call `skillset.list`. As a Person, you see every skill set on this Installation. Each entry has the skill set ID, name, `state`, `edited`, and, when the skill set is mapped to a folder on this computer, `folder`: the folder's absolute path. An entry without `folder` is not mapped here. Ask the person to map it on the Skill Sets page if they want it.

Each skill is a folder `<folder>/skills/<name>/` with a `SKILL.md`. Call `skill.list` with the `skillSetId` to list them.

### Link, never copy

Link all the skills of the skill set. Link each `<folder>/skills/<name>/` folder into your harness's skill folder with a symbolic link, under its own folder name `<name>`. For Claude Code, that is `~/.claude/skills/<name>` for the person, or `.claude/skills/<name>` in a project. For another harness, use that harness's own skill folder.

- Link, never copy. A copy does not get new revisions.
- Link every skill under its own folder name: the link name must be the folder name. A skill can refer to another skill in the same set as `../<skill>/…`. Some tools, such as Node, resolve `..` in the path text, so `<harness>/plan/../myflow/x.mjs` becomes `<harness>/myflow/x.mjs`: the linked `myflow` skill. If a skill that another skill needs can't be linked under its folder name, references to it break.
- Never replace an existing entry in the harness's skill folder. Never link over a file, folder or link that you did not make. A link that already points at the same `<folder>/skills/<name>/` is already in place: keep it.
- Before you link, check every skill your harness already loads, not only the entries in its skill folder. That includes skills from plugins, which may have a namespaced name such as `<plugin>:<skill>`, and skills from any other source.
- When a name is already in use, when two skill sets have a skill with the same name, or when a skill set duplicates skills that an installed plugin or another source already provides, ask the person which one to link. Never pick one yourself, and never end up with both silently.

### Who makes the links

These rules apply whoever makes the links: you, the person, or a skill set's own setup or onboarding script. Link the whole set, each skill under its folder name. Link, never copy. Never replace an entry you didn't make. Ask on a clash. When a skill set's setup script makes the links, check that it follows these rules.

### After a revision

A revision can add, rename or remove skills. After the person applies a revision, check the links again. Link new skills, and ask the person before you remove a link to a skill that is gone.

### Edits and scripts

The links point at the mapped folder. When you or the person change a file there, Skill Sets shows the skill set as edited (`edited` is true). It then holds new revisions until the person decides on the Skill Sets page. Publishing is the person's decision, through the Skill Sets page or `revision.publish`. Do not publish unless the person asks you to.

Cloudless never runs scripts. Your harness and the person decide whether a skill's scripts run.

A script runs where the skill's instructions say. Read them before you run it. A script that works on a repository runs in that repository: the current folder, or the folder that an explicit option names. It does not run in the mapped folder. A well-made script finds its own files from its real location, not from the current folder, so it works through a link from any folder.

Anything a script writes inside the mapped folder, such as `__pycache__/` or output files, makes the skill set edited. Write output outside the skill set, or ask the person to add `ignore` patterns to `skillset.json`.

## Prepare a skill collection used outside Cloudless

Do this when the person brings skills they used with a coding agent outside Cloudless, and asks you to review them before they share the skill set. Work in the mapped folder. If `skillset.list` has no `folder` for it, ask the person to add the folder on the Skill Sets page first; it stays private until they share it.

Change nothing until the person approves your proposal (step 7).

The recommended layout:

```
<set>/
  README.md
  skillset.json
  skills/<name>/SKILL.md
  skills/<name>/scripts/
  skills/<name>/references/
  skills/<name>/assets/
```

Each skill keeps its scripts, references and assets inside its own folder. A skill may refer to another skill in the same set as `../<skill>/…`.

1. Compare the folder with the recommended layout. List each difference. A `SKILL.md` outside `skills/<name>/`, such as `<name>/SKILL.md` at the top level, is not read: propose moving that skill to `skills/<name>/`. A `SKILL.md` at the top of the set is a single skill: propose moving it, with its files, to `skills/<its name>/`. Skills moved together keep their `../<skill>/` references. A skill file named in the wrong case, such as `skill.md` or `Skill.md`, is not read: propose renaming it. Rename it to `SKILL.md`, in two steps (through a temporary name) on a computer whose disk ignores case.
2. Read `README.md`. Draft one if it is missing, or draft improvements: what the skill set is for, who it is for, and its skills. Do not write it yet; it is part of the proposal in step 6.
3. Keep every reference inside the skill set. A skill refers to its own files by paths relative to its own folder, such as `scripts/check.sh`, and to another skill in the same set as `../<skill>/…`. Your harness gives a skill an absolute base folder, which is the link. Some tools, such as Node, resolve `..` in the path text, so `<base>/../<skill>/x.mjs` finds the sibling skill only because every skill is linked under its own folder name. A folder that isn't a skill is never linked, so never refer to one, such as `_shared/`, or to anything outside the set. Find:
   - references to a folder that isn't a skill, such as `_shared/` or `../_shared/`;
   - paths outside the skill set, such as absolute paths, `~/`, or `../../`.
   `../<sibling skill>/` is fine. Resolve each relative path from the file that contains it: a script in `skills/plan/scripts/` that uses `../references/a.md` stays in its own skill, and `../../myflow/x.mjs` reaches a sibling skill. Flag a path only when it lands outside `skills/<a skill>/`.
4. Check that each `SKILL.md` has `name` and `description` in its frontmatter.
5. Check that each script and reference is named by a path relative to the skill's own folder.
6. Check the scripts against "Scripts in a skill set". Look hardest at guidelines 2, 3, 4 and 7, because they break a skill set on other computers: a script that needs something installed first, finds its files from the current folder, writes into the skill set, or uses shell forms that only work on Linux. List what you find, with the file and line.
7. Propose the changes: which files move, which references change, and what you found in the scripts. Files that several skills share belong in one skill that the others refer to with `../<skill>/…`, not in a support folder. Get the person's approval before you change a file.
8. When you are done, remind the person that publishing is their decision.

## Scripts in a skill set

A skill set's scripts run on every Member's computer, Mac and Linux, from wherever the skill set's folder is. These guidelines keep them working there.

1. **Declare what the scripts need** in the README, such as `node >= 20`.
2. **Need nothing installed.** No package install, no build step, and no network fetch before a script can start. Use the runtime's built-in modules, or code kept in the skill set.
3. **Find your own files from the script's real location**, such as `import.meta.url` in Node, or `$(cd "$(dirname "$0")" && pwd -P)` in shell. Never find them from the current folder. Take the repository to work on as the current folder or an explicit option, and keep the two separate.
4. **Never write into the skill set.** Writing there makes it edited and holds back revisions. Keep state and settings in a per-user folder, such as `~/.<tool>/`, and write output to the target repository.
5. **One entry point with subcommands**, JSON output and meaningful exit codes, rather than many loose scripts.
6. **Share code through a skill**, as `../<skill>/…`, not through a folder that isn't a skill.
7. **POSIX `sh` for Mac and Linux.** Avoid GNU-only forms, such as `sed -i` without a suffix, and `readlink -f`.
8. **Decide about tests deliberately.** Tests are scripts too, so sharing them adds to every acknowledgement review. Excluding them with `ignore` in `skillset.json` keeps them with the author only. Either is valid.
9. **Keep skill text agent-neutral.** Put agent-specific names, such as environment variables, in one module.
10. **Batch script changes, and say why in the revision summary.** Everyone acknowledges a revision that changes scripts, on every Installation, headless ones included.

## Revisions and publishing

`revision.list` lists a skill set's revisions, newest first, {revision_page} per page: number, publisher, time sent, summary, and whether it changes scripts.

Publishing is for people. `revision.publish` publishes the mapped folder as a new revision with a summary of 1 to {summary_max} characters. Only a Person's own agent can call it, such as an agent that uses the External Gateway on this computer. An in-app Agent is refused with `skillsets.actor_unauthorized`. The same holds for `skillset.share` and `revision.publication.cancel`.

Publishing is refused unless the folder is based on the latest revision. That includes while a newer revision is held because of local edits, or waits for the person to acknowledge script changes (`skillsets.not_on_latest`). The person resolves that on the Skill Sets page. Do not publish unless the person asks you to.

`skillset.share` shares a private skill set with the Workspace: its mapped folder becomes revision 1. Sharing is final. Share only when the person asks you to, and tell them first that every Member will get the files. Check the folder for scripts and possible secrets with them before you share.

A share or publish finishes in the background. Until it is offered to the Workspace, `revision.publication.cancel` gives it up and sends nothing. Once offered, it is refused with `skillsets.publication_in_progress`, and the publication completes.

### Review an incoming revision

`revision.review` shows what the latest revision changes before it is applied to the folder here: each changed file, whether it is a script or executable, and possible secrets as a line number and a label, never the value. `edits` lists the local edits that applying would replace, and `overlapping` the paths both change. It only reads. When the copy is on the latest revision, it is refused with `skillsets.nothing_incoming`. Read a changed file in a copy that already has the revision, such as the publisher's folder.

### Script changes on a headless Installation

A revision that adds, removes or changes a script, or changes an executable flag, waits until it is acknowledged, on every Installation. That includes a headless Installation, which has no Skill Sets page. There, `skillset.list` shows the skill set as `waiting_for_acknowledgement`.

Acknowledging is the person's decision. Do it only when the person asks you to.

Review it with the `revision.review` Port. Acknowledging is not a Port: `skillset.acknowledge` (and `skillset.review`, which returns the same review under `review`) are Package requests, not Ports, so `cdls` cannot call them. The operator runs them on the headless computer with `cloudless-headless --data-dir <dir> package request`, which takes `--workspace`, `--package` (this Package's identity, as `packages list` shows it), `--operation`, `--contract-digest` and `--input` (a JSON file, or `-` for standard input):

1. Call `revision.review` with `skillSetId`, or send `skillset.review` with `skillSetId`. Either gives the `revisionId`, its `summary`, and `changes`: each changed file's `path`, whether it is a `script` or `executable`, and its possible `secrets`, each a line number and a label.
2. Check each changed script and each flagged line, in a copy that already has this revision, such as the publisher's folder or another computer where it is applied. Tell the person what you found.
3. Find the contract digest with `package schema --workspace <id> --package <identity> --operation skillset.acknowledge`.
4. When the person decides to acknowledge it, send `skillset.acknowledge` with `skillSetId` and that `revisionId`. The Installation then applies the revision. If a newer revision arrived in the meantime, it is refused with `skillsets.revision_changed`: review again.

## Changes

Subscribe to `skillsets.changed` to hear that skill sets may have changed. The event is empty. List or read again when it arrives, and after you reconnect.
