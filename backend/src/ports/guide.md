# Skill Sets guide

## Which part to read

Read "What a skill set is" first. Then read only the part for you:

- **An in-app Agent** runs inside Cloudless. It has no shell and sees no paths. Read "Find a skill", "Read a skill" and "For an in-app Agent: scripts and commands".
- **An external coding agent**, such as Claude Code or Codex, reaches these Ports with `cdls` on the person's computer. It has a filesystem and a shell. Read "For an external coding agent: install a skill set in your harness". When the person asks you to review a skill collection before they share it, also read "Prepare a skill collection used outside Cloudless".

All agents can read "Revisions and publishing" and "Changes".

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
- When a name is already in use, or two skill sets have a skill with the same name, ask the person which one to link. Never pick one yourself.

### After a revision

A revision can add, rename or remove skills. After the person applies a revision, check the links again. Link new skills, and ask the person before you remove a link to a skill that is gone.

### Edits and scripts

The links point at the mapped folder. When you or the person change a file there, Skill Sets shows the skill set as edited (`edited` is true). It then holds new revisions until the person decides on the Skill Sets page. Publishing is the person's decision, through the Skill Sets page or `revision.publish`. Do not publish unless the person asks you to.

Cloudless does not run scripts. Your harness and the person decide whether a skill's scripts run.

A script run through a link runs in the mapped folder. Anything it writes there, such as `__pycache__/` or output files, also makes the skill set edited. Write output outside the skill set, or ask the person to add `ignore` patterns to `skillset.json`.

## Prepare a skill collection used outside Cloudless

Do this when the person brings skills they used with a coding agent outside Cloudless, and asks you to review them before they share the skill set. Work in the mapped folder. If `skillset.list` has no `folder` for it, ask the person to add the folder on the Skill Sets page first; it stays private until they share it.

Change nothing until the person approves your proposal (step 6).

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
6. Propose the changes: which files move, and which references change. Files that several skills share belong in one skill that the others refer to with `../<skill>/…`, not in a support folder. Get the person's approval before you change a file.
7. When you are done, remind the person that publishing is their decision.

## Revisions and publishing

`revision.list` lists a skill set's revisions, newest first, {revision_page} per page: number, publisher, time sent, summary, and whether it changes scripts.

Publishing is for people. `revision.publish` publishes the mapped folder as a new revision with a summary of 1 to {summary_max} characters. Only a Person's own agent can call it, such as an agent that uses the External Gateway on this computer. An in-app Agent is refused with `skillsets.actor_unauthorized`.

Publishing is refused unless the folder is based on the latest revision. That includes while a newer revision is held because of local edits, or waits for the person to acknowledge script changes (`skillsets.not_on_latest`). The person resolves that on the Skill Sets page. Do not publish unless the person asks you to.

## Changes

Subscribe to `skillsets.changed` to hear that skill sets may have changed. The event is empty. List or read again when it arrives, and after you reconnect.
