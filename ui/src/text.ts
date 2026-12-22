/** What the person reads for each Backend refusal and problem code. */

import { isPackageRequestError } from "@cloudless/package-ui-sdk";

import type { Change, FolderProblem, ManifestProblem, PathChange, RevisionRef, Split } from "./contract.generated";

/** Why a folder cannot be mapped (`skillsets.mapping_refused` `reason`). */
export const MAPPING_REFUSAL_TEXT: Readonly<Record<string, string>> = {
  not_absolute: "Enter an absolute path that starts with /.",
  not_found: "No folder exists at this path.",
  not_a_directory: "This path is a file, not a folder.",
  unreadable: "Cloudless cannot read this folder.",
  inside_data_directory: "This folder is inside the Cloudless data folder. Choose another folder.",
  contains_data_directory: "This folder contains the Cloudless data folder. Choose a folder further down.",
  overlapping_mapping: "This folder is mapped already, or it contains or is inside a mapped folder.",
  git_working_tree: "This folder is inside a git working tree. Confirm the warning to map it.",
  too_many_files: "This folder holds more files than a skill set may (2,000). Add ignore patterns to skillset.json, or choose a smaller folder.",
  not_empty: "This folder is not empty. Joining needs an empty folder, or a new one that Cloudless creates.",
};

/** What is missing or wrong in a folder that should be a skill set. */
export const MANIFEST_PROBLEM_TEXT: Readonly<Record<ManifestProblem, string>> = {
  manifest_missing: "There is no skillset.json at the top of the folder.",
  manifest_unreadable: "skillset.json cannot be read.",
  manifest_too_large: "skillset.json is larger than 64 KiB.",
  manifest_not_json: "skillset.json is not valid JSON.",
  manifest_not_object: "skillset.json must hold a JSON object, such as {\"name\": \"My skills\"}.",
  name_missing: "skillset.json needs a \"name\".",
  name_invalid: "The \"name\" in skillset.json must be text of 1 to 80 characters on one line.",
  description_invalid: "The \"description\" in skillset.json must be text of at most 1,000 characters.",
  ignore_invalid: "The \"ignore\" in skillset.json must be a list of at most 100 patterns, each 1 to 200 characters.",
  readme_missing: "There is no README.md at the top of the folder.",
  too_many_files: "The folder holds more than 2,000 files that are not ignored.",
};

/** The problems that a person fixes by editing an existing skillset.json. */
const MANIFEST_FILE_PROBLEMS: ReadonlySet<ManifestProblem> = new Set<ManifestProblem>([
  "manifest_unreadable",
  "manifest_too_large",
  "manifest_not_json",
  "manifest_not_object",
  "name_missing",
  "name_invalid",
  "description_invalid",
  "ignore_invalid",
]);

/** Whether a preview's problems are in a skillset.json that is already there. */
export function hasManifestFileProblem(problems: readonly ManifestProblem[]): boolean {
  return problems.some((problem) => MANIFEST_FILE_PROBLEMS.has(problem));
}

/** What to do about a skillset.json that is there but not valid. Cloudless never rewrites it. */
export const MANIFEST_FIX_HINT =
  "Open skillset.json in this folder, fix it, then Preview again. Cloudless does not change a skillset.json that is already there. The smallest valid one is one line:";

/** The smallest valid skillset.json, shown with the hint. */
export const MANIFEST_EXAMPLE = "{\"name\": \"My skills\"}";

/** The longest skill set name and description, in characters (the manifest rules). */
export const NAME_MAX_CHARS = 80;
export const DESCRIPTION_MAX_CHARS = 1000;

/** Why a name for a new skillset.json cannot be used, or `null` when it can. */
export function nameProblem(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed === "") return "Enter a name for the skill set.";
  if ([...trimmed].length > NAME_MAX_CHARS || /\p{Cc}/u.test(trimmed)) {
    return `Shorten the name to ${NAME_MAX_CHARS} characters on one line.`;
  }
  return null;
}

/** Why a description for a new skillset.json cannot be used, or `null` when it can. */
export function descriptionProblem(description: string): string | null {
  return [...description].length > DESCRIPTION_MAX_CHARS
    ? "Shorten the description to 1,000 characters."
    : null;
}

/** A sentence about a folder the latest scan could not use as it is. */
export function folderProblemText(problem: FolderProblem, folder: string): string {
  switch (problem) {
    case "folder_missing":
      return `The folder ${folder} is missing. Put it back, or unmap this skill set and map another folder.`;
    case "manifest_invalid":
      return "This folder is no longer a valid skill set. The page shows what it had last.";
    case "unreadable":
      return `Cloudless cannot read ${folder}. The page shows what it had last.`;
  }
}

/** A mapped folder keeps `count` SKILL.md files outside `skills/<name>/SKILL.md`. */
export function outsideSkillsText(count: number): string {
  const found = count === 1 ? "Found 1 skill that isn't at skills/<name>/SKILL.md." : `Found ${count} skills that aren't at skills/<name>/SKILL.md.`;
  return `${found} Skill Sets only reads skills there. The Configuration tab shows the layout. A coding agent can move them for you: ask it to follow the preparation pass in the Skill Sets guide (the runtime.guide Port).`;
}

/** A mapped folder has `count` files named SKILL.md in another case, such as skill.md. */
export function misnamedSkillsText(count: number): string {
  const named = count === 1
    ? "1 skill is named skill.md, or SKILL.md in another case. Rename it to SKILL.md."
    : `${count} skills are named skill.md, or SKILL.md in another case. Rename them to SKILL.md.`;
  return `${named} Skill Sets and coding agents only read SKILL.md. A coding agent can rename them for you: ask it to follow the preparation pass in the Skill Sets guide (the runtime.guide Port).`;
}

/** The Skills tab and the list's sharing mark. */
export const PAGE_TEXT = Object.freeze({
  skillsTab: "Skills",
  noSkills: "No skills yet. A skill is a folder skills/<name>/ with a SKILL.md.",
  sharedMark: "Shared with the Workspace",
});

/** Why an apply stopped with `path_exists`: a file of the person's own is where the revision adds one. */
export function pathExistsText(path: string, revisionNumber: number): string {
  return `${path} is already in the folder, and revision ${revisionNumber} now shares it. Move or rename your copy, then Try again.`;
}

/** The text for a failed request: a known refusal explained, or the error code. */
export function refusalText(error: unknown, fallback: string): string {
  if (!isPackageRequestError(error) || error.packageError === null) return fallback;
  const { code, details } = error.packageError;
  if (code === "skillsets.mapping_refused") {
    const reason = typeof details.reason === "string" ? details.reason : "";
    return MAPPING_REFUSAL_TEXT[reason] ?? fallback;
  }
  if (code === "skillsets.manifest_invalid") {
    const problems = Array.isArray(details.problems) ? details.problems : [];
    const lines = problems
      .filter((problem): problem is ManifestProblem => typeof problem === "string" && problem in MANIFEST_PROBLEM_TEXT)
      .map((problem) => MANIFEST_PROBLEM_TEXT[problem]);
    return ["This folder is not a skill set yet.", ...lines].join(" ");
  }
  if (code === "skillsets.picker_unavailable") {
    return "This build has no folder chooser. Type the folder's path instead.";
  }
  if (code === "skillsets.picker_busy") return "A folder chooser is open already.";
  if (code === "skillsets.already_mapped") return "This skill set is mapped to a folder already.";
  const limit = typeof details.limit === "number" ? details.limit : null;
  const path = typeof details.path === "string" ? details.path : "";
  switch (code) {
    case "skillsets.too_many_files":
      return `A revision holds at most ${(limit ?? 1000).toLocaleString("en-US")} files. Add ignore patterns to skillset.json to leave some out.`;
    case "skillsets.file_too_large":
      return `${path} is larger than 16 MiB, the most one file in a revision may be. Leave it out with an ignore pattern in skillset.json.`;
    case "skillsets.revision_too_large":
      return "The files add up to more than 64 MiB, the most one revision may hold. Leave some out with ignore patterns in skillset.json.";
    case "skillsets.record_too_large":
      return "The list of files is too long for one revision (256 KiB). Use fewer files or shorter paths.";
    case "skillsets.path_invalid":
      return `${path} cannot be shared. A path must be at most 255 bytes, with no backslash, control character or invisible formatting character, no .git file or folder in any case, and no name ending in .cloudless-tmp.`;
    case "skillsets.paths_collide": {
      const other = typeof details.other === "string" ? details.other : "another path";
      return `${path} and ${other} cannot both be shared: on some computers they are the same file or folder, because their names differ only in upper and lower case or in how accented letters are stored, or a file has the name of a folder. Rename one of them, then publish again.`;
    }
    case "skillsets.folder_changed":
      return "A file changed while Cloudless was copying it. Try again.";
    case "skillsets.folder_problem":
      return "The folder cannot be shared as it is. Fix the problem the page shows, then try again.";
    case "skillsets.nothing_to_publish":
      return "Nothing to publish: your copy matches the latest revision.";
    case "skillsets.not_on_latest": {
      const latest = typeof details.latestNumber === "number" ? details.latestNumber : null;
      return latest === null
        ? "Your copy is not based on the latest revision, so it cannot be published."
        : `Can't publish yet: revision ${latest} is newer than your copy. Apply revision ${latest} first, then publish.`;
    }
    case "skillsets.nothing_incoming":
      return "Your copy is based on the latest revision already.";
    case "skillsets.edits_changed":
      return "Your edits changed since you looked at them. Review them again.";
    case "skillsets.not_held":
      return "The latest revision is not held, so there are no edits to overwrite.";
    case "skillsets.acknowledgement_required":
      return "This revision changes scripts. Review and acknowledge them first.";
    case "skillsets.apply_pending":
      return "The latest revision is being applied already.";
    case "skillsets.no_failed_apply":
      return "There is no stopped apply to try again.";
    case "skillsets.already_shared":
      return "This skill set is shared already. Publish a revision instead.";
    case "skillsets.not_shared":
      return "This skill set is not shared yet. Share it first.";
    case "skillsets.publication_pending":
      return "This skill set is being shared or published already.";
    case "skillsets.publication_in_progress":
      return "The revision is being sent now and can no longer be cancelled.";
    case "skillsets.summary_invalid":
      return "Write a summary of at most 280 characters on one line.";
    case "skillsets.sharing_unavailable":
      return "Sharing is not available in this Package's current setup.";
    case "skillsets.not_available":
      return "This skill set cannot be joined: it is not shared, or it is on this computer already.";
    case "skillsets.join_pending":
      return "This skill set is being downloaded already.";
    case "skillsets.revision_changed":
      return "A newer revision arrived while you reviewed this one. Review again.";
    case "skillsets.join_required":
      return "This skill set is shared. Join it into an empty or new folder instead.";
    case "skillsets.file_exists":
      return `${path || "A file"} is in the folder now, and Cloudless never replaces it. Preview the folder again.`;
    case "skillsets.write_failed":
      return `Cloudless could not write ${path || "a file"} into this folder. Check that you can change files in it, then try again.`;
    case "skillsets.storage_failed":
      return "Cloudless could not read or save this Package's data on this computer. Try again.";
    case "skillsets.storage_unsupported":
      return "This Package's data was saved by a newer version of the Package. Update the Package to use it.";
    case "skillsets.not_mapped":
      return "This skill set is not mapped to a folder on this computer. Map a folder first.";
    case "skillsets.picker_failed":
      return "The folder chooser did not open. Type the folder's path instead.";
    case "skillsets.no_join":
      return "This skill set is not being downloaded, so there is nothing to cancel.";
    case "skillsets.no_publication":
      return "Nothing is being shared or published for this skill set, so there is nothing to cancel.";
    case "skillsets.content_mismatch":
      return "A downloaded file did not match the revision. Cloudless keeps trying.";
    case "skillsets.author_mismatch":
      return "The revision was sent under a different key than this Installation's, so Cloudless stopped. Publish again.";
    default:
      break;
  }
  if (code === "skillsets.not_found") return "This skill set is no longer on this computer.";
  return fallback;
}

/** A byte count for people: B, KB or MB. */
export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** "1 file", "2 files". */
export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** What a join waits for now. */
export function joinProgressText(progress: string, present: number, total: number, folder: string): string {
  switch (progress) {
    case "waiting_for_key":
      return "Waiting for the key to this Workspace's skill set content. It arrives when a Member who has it is online.";
    case "fetching":
      return `Downloading files: ${present} of ${total}.`;
    case "unavailable":
      return `No one who has these files is online right now (${present} of ${total} here). The download continues when someone is.`;
    case "writing":
      return `Writing the files into ${folder}…`;
    case "failed":
      return `The download stopped because a file in ${folder} changed or could not be written. The files written so far stay there.`;
    default:
      return "Getting ready to download…";
  }
}

/** A Unix-milliseconds time for people, in this computer's time zone. */
export function formatTime(ms: number): string {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** A local edit as the Files tab marks it. */
export function localChangeText(change: Change): string {
  switch (change) {
    case "added":
      return "added here";
    case "removed":
      return "removed here";
    case "mode":
      return "flag changed here";
    default:
      return "edited here";
  }
}

/** An incoming change as the Files tab marks it. */
export function incomingChangeText(change: Change, number: number): string {
  return `${change === "mode" ? "flag changed" : change} in rev ${number}`;
}

/** What overwriting does to one local edit. */
export function overwriteText(edit: PathChange): string {
  switch (edit.change) {
    case "added":
      return "added here — deleted";
    case "removed":
      return "removed here — restored";
    case "mode":
      return "flag changed here — reset";
    default:
      return "edited here — replaced";
  }
}

/** The most other tips one revision closes (the revision format's limit). */
const MAX_CLOSES = 16;

/** Names in a sentence: "Ana", "Ana and Ben", "Ana, Ben and Cy". */
function names(list: readonly string[]): string {
  const unique = [...new Set(list)];
  if (unique.length <= 1) return unique[0] ?? "";
  return `${unique.slice(0, -1).join(", ")} and ${unique[unique.length - 1]}`;
}

/** The split message: where the history split, who published, and how to resolve it. */
export function splitText(split: Split, latest: RevisionRef): string {
  const resolve = split.otherCount > MAX_CLOSES
    ? `Publishing a new revision closes the ${MAX_CLOSES} newest branches; publish again to close the rest.`
    : "Publishing a new revision resolves the split.";
  const from = split.fromNumber;
  const other = split.others[0];
  if (split.otherCount === 1 && other !== undefined && from !== null
    && other.number === from + 1 && latest.number === from + 1) {
    const both = other.publisher === latest.publisher
      ? `${latest.publisher} published revision ${from + 1} twice from it.`
      : `${other.publisher} and ${latest.publisher} both published revision ${from + 1} from it.`;
    const mine = other.publisher === latest.publisher
      ? "the later one as the latest; the other"
      : `${latest.publisher}'s as the latest; ${other.publisher}'s`;
    return `The history split at revision ${from}. ${both} Everyone sees ${mine} stays in the list. ${resolve}`;
  }
  const at = from === null ? "" : ` at revision ${from}`;
  const branches = split.otherCount === 1 ? "another branch" : `${split.otherCount} other branches`;
  const stay = split.otherCount === 1 ? "it stays" : "they stay";
  return `The history split${at}. ${names(split.others.map((tip) => tip.publisher))} published on ${branches}. Everyone sees revision ${latest.number} by ${latest.publisher} as the latest; ${stay} in the list. ${resolve}`;
}

/** The Configuration page: the recommended skill set layout and how to keep skills portable. */
export const CONFIGURATION_TEXT = Object.freeze({
  label: "Skill set layout",
  layout: {
    title: "Recommended layout",
    intro: "Lay out a skill set folder like this.",
    caption: "The layout coding agents expect, and the one Skill Sets reads.",
    tree: [
      "my-skill-set/",
      "  README.md      what the set is for",
      "  skillset.json  created when you add the folder",
      "  skills/",
      "    <skill>/",
      "      SKILL.md   one folder per skill",
      "      scripts/   kept inside the skill",
      "      references/",
      "      assets/",
    ].join("\n"),
    notes: [
      "README.md says what the set is for, and who it's for.",
      "skillset.json holds the set's name and description. If the folder has none, Cloudless creates it when you add the folder.",
      "Each skill keeps its scripts, references and assets inside its own folder.",
    ],
  },
  selfContained: {
    title: "Keep references inside the set",
    intro: "So skills work wherever an agent links them.",
    body: [
      "Each skill refers to its own files by paths relative to its own folder, such as scripts/check.sh. A skill may refer to another skill in the same set as ../<skill>/…, such as ../myflow/scripts/run.mjs.",
      "Coding agents load a skill set by linking each skill's folder into their own skills folder. So link every skill of the set under its own folder name: the link name must be the folder name. A ../<skill>/ path breaks when that skill isn't linked under its folder name.",
      "Never refer to a folder that isn't a skill, such as _shared/, or to anything outside the set.",
      "Files that several skills share belong in one skill that the others refer to with ../<skill>/…, not in a support folder.",
    ],
  },
  scripts: {
    title: "Scripts",
    intro: "So scripts work on every Member's computer.",
    points: [
      "Need nothing installed: no package install, build step or download first.",
      "Find the script's own files from its own location, not the current folder.",
      "Never write into the skill set. Write output to the repository you work on.",
      "Use POSIX sh, so shell scripts run on Mac and Linux.",
      "Batch script changes. Everyone acknowledges each revision that changes a script.",
    ],
    more: "The rest is in the \"Scripts in a skill set\" section of the Skill Sets guide for agents (the runtime.guide Port).",
  },
  reads: {
    title: "What Skill Sets reads",
    intro: "What counts as a skill, and what is left out.",
    body: [
      "Skill Sets reads skills only from skills/<name>/SKILL.md, and tells you when it finds a SKILL.md anywhere else.",
      "The name must be SKILL.md in capitals. Skill Sets tells you about a skill.md, and doesn't read it.",
      "A folder under skills/ without a SKILL.md isn't a skill.",
      ".git is always ignored.",
    ],
  },
  outside: {
    title: "Bringing skills from outside Cloudless",
    intro: "Skills you've used with a coding agent before.",
    body: [
      "Before you share them, ask that agent to review the collection against the Skill Sets guide for agents (the runtime.guide Port), and fix what it finds.",
    ],
  },
});
