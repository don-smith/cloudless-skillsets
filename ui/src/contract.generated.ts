// Generated from ui-contract.json by cloudless-contract-types. Do not edit.

export type File = {
  readonly "executable": boolean;
  readonly "path": string;
  readonly "script": boolean;
  readonly "secrets": readonly Finding[];
  readonly "size": number;
};

export type Finding = {
  readonly "label": string;
  readonly "line": number;
};

export type FolderPath = string;

export type FolderProblem = "folder_missing" | "manifest_invalid" | "unreadable";

export type IgnorePattern = string;

export type ManifestProblem = "manifest_missing" | "manifest_unreadable" | "manifest_too_large" | "manifest_not_json" | "manifest_not_object" | "name_missing" | "name_invalid" | "description_invalid" | "ignore_invalid" | "readme_missing" | "too_many_files";

export type PanelLayout = {
  readonly [key: string]: PanelLayoutEntry;
};

export type PanelLayoutEntry = {
  readonly "collapsed": boolean;
  readonly "width": number;
};

export type Preview = {
  readonly "bytes": number;
  readonly "description": string | null;
  readonly "files": number;
  readonly "folder": FolderPath;
  readonly "gitRoot": string | null;
  readonly "name": string | null;
  readonly "possibleSecrets": number;
  readonly "problems": readonly ManifestProblem[];
  readonly "ready": boolean;
  readonly "scripts": number;
  readonly "skills": number;
  readonly "truncated": boolean;
};

export type Skill = {
  readonly "description": string | null;
  readonly "name": string;
  readonly "path": string;
  readonly "problem": ("front_matter_missing" | "name_missing" | "description_missing" | "unreadable") | null;
};

export type SkillSetDetail = {
  readonly "agentEnabled": boolean;
  readonly "description": string | null;
  readonly "folder": string | null;
  readonly "id": SkillSetId;
  readonly "lastFolder": string | null;
  readonly "manifestProblems": readonly ManifestProblem[];
  readonly "name": string;
  readonly "problem": FolderProblem | null;
  readonly "readme": {
    readonly "markdown": string;
    readonly "truncated": boolean;
  } | null;
  readonly "skills": readonly Skill[];
};

export type SkillSetId = string;

export type SkillSetSummary = {
  readonly "agentEnabled": boolean;
  readonly "folder": string | null;
  readonly "id": SkillSetId;
  readonly "name": string;
  readonly "problem": FolderProblem | null;
};

export type UiState = {
  readonly "layout"?: PanelLayout;
};

export type PackageContract = {
  readonly requests: {
    readonly "skillset.agent.set": { readonly request: {
        readonly "enabled": boolean;
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.create": { readonly request: {
        readonly "confirmGit"?: boolean;
        readonly "path": FolderPath;
        readonly "skillSetId"?: SkillSetId;
      }; readonly response: {
        readonly "skillSetId": SkillSetId;
      } };
    readonly "skillset.files": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "defaultIgnores": readonly IgnorePattern[];
        readonly "files": readonly File[];
        readonly "ignored": number;
        readonly "manifestIgnores": readonly IgnorePattern[];
        readonly "symlinks": readonly string[];
        readonly "truncated": boolean;
        readonly "unreadable": readonly string[];
      } };
    readonly "skillset.get": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "skillSet": SkillSetDetail;
      } };
    readonly "skillset.preview": { readonly request: {
        readonly "path": FolderPath;
      }; readonly response: {
        readonly "preview": Preview;
      } };
    readonly "skillset.unmap": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "folder": FolderPath;
      } };
    readonly "skillsets.list": { readonly request: Record<string, never>; readonly response: {
        readonly "skillSets": readonly SkillSetSummary[];
      } };
    readonly "skillsets.ui_state.get": { readonly request: Record<string, never>; readonly response: {
        readonly "state": UiState | null;
      } };
    readonly "skillsets.ui_state.put": { readonly request: {
        readonly "state": UiState;
      }; readonly response: Record<string, never> };
  };
  readonly subscriptions: {
    readonly "picker.choose": { readonly request: Record<string, never>; readonly event: {
        readonly "outcome": "selected";
        readonly "path": FolderPath;
      } | {
        readonly "outcome": "cancelled";
      } };
    readonly "skillsets.changed": { readonly request: Record<string, never>; readonly event: Record<string, never> };
  };
};
