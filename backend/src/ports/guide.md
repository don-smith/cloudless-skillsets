# Skill Sets guide

## What a skill set is

A skill set is a folder of agent skills, scripts and assets on this computer. Each skill set has an ID, a name and a `README.md`. A skill is a folder `skills/<name>/` with a `SKILL.md`, whose front matter gives the skill's `name` and `description`.

A skill set is private to this Installation, or shared with the Workspace. A shared skill set has numbered revisions. Each Person maps it to a folder on their own computer.

If you are an in-app Agent, you see only the skill sets your Person switched on for you. You never see folder paths. A Person sees every skill set on this Installation.

## Find a skill

1. Call `skill.list` with `name` to find a skill by its name. The match is exact and ignores case. Call it without `name` to list every skill you can see.
2. Each result gives the skill set ID and name, the skill's name and description, and its `path`, such as `skills/plan`.
3. Call `skillset.list` to see the skill sets themselves and their state.

### When several skill sets have the same skill

`skill.list` returns every match. If more than one skill set has a skill with the name you want, ask the person which skill set to use. Show them the skill set names and the descriptions. Never pick one yourself. One skill set never extends or replaces another.

## Read a skill

1. Call `skill.read` with the `skillSetId` and the skill's `path`. It returns the `SKILL.md` text and the files in the skill's folder.
2. Call `file.read` with the `skillSetId` and a file's `path` to read any other text file of the skill set. Paths are relative to the skill set's folder, such as `skills/plan/reference.md`.
3. `file.read` returns at most about {page_kib} KiB per call. When `nextOffset` is not null, call again with `offset` set to it. Stop when `nextOffset` is null. If `sha256` changes between pages, the file changed: start again from offset 0.

You read the files as the folder holds them now. These are the same files that agents outside Cloudless see in that folder.

`file.read` refuses:

- a binary or non-UTF-8 file (`skillsets.file_not_text`);
- a file larger than {max_file_mib} MiB (`skillsets.file_too_large`);
- a path outside the skill set, through a symbolic link, or one the skill set ignores, such as `.git/`, `node_modules/` or `.env` (`skillsets.path_refused`).

A shared skill set that is not mapped to a folder on this computer has no files here. `skill.read` and `file.read` refuse it with `skillsets.not_mapped`. Ask the person to map it on the Skill Sets page.

## Scripts

Cloudless does not run scripts. A skill can tell you to run one of its scripts. Run it yourself, with your own tools, in the skill set's folder, and only when the person agrees to it. `skill.read` and `file.read` mark scripts with `script: true`.

## Revisions and publishing

`revision.list` lists a skill set's revisions, newest first, {revision_page} per page: number, publisher, time sent, summary, and whether it changes scripts.

Publishing is for people. `revision.publish` publishes the mapped folder as a new revision with a summary of 1 to {summary_max} characters. Only a Person's own agent can call it, such as an agent that uses the External Gateway on this computer. An in-app Agent is refused with `skillsets.actor_unauthorized`.

Publishing is refused unless the folder is based on the latest revision. That includes while a newer revision is held because of local edits, or waits for the person to acknowledge script changes (`skillsets.not_on_latest`). The person resolves that on the Skill Sets page. Do not publish unless the person asks you to.

## Changes

Subscribe to `skillsets.changed` to hear that skill sets may have changed. The event is empty. List or read again when it arrives, and after you reconnect.
