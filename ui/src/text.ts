/** What the person reads for each Backend refusal and problem code. */

import { isPackageRequestError } from "@cloudless/package-ui-sdk";

import type { FolderProblem, ManifestProblem } from "./contract.generated";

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
