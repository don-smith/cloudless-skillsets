// Generated from ui-contract.json by cloudless-contract-types. Do not edit.

export type Branch = "other" | "merged" | "side";

export type Change = "added" | "modified" | "removed" | "mode";

export type EditsToken = string;

export type ErrorCode = string;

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

export type Incoming = {
  readonly "changed": number;
  readonly "changesScripts": boolean;
  readonly "errorCode": ErrorCode | null;
  readonly "errorPath": string | null;
  readonly "overlapping": readonly string[];
  readonly "present": number;
  readonly "progress": ("fetching" | "writing") | null;
  readonly "revision": RevisionRef;
  readonly "state": IncomingState;
  readonly "summary": string;
  readonly "total": number;
};

export type IncomingReview = {
  readonly "acknowledged": boolean;
  readonly "baseNumber": number;
  readonly "changes": readonly ReviewChange[];
  readonly "edits": readonly PathChange[];
  readonly "editsToken": EditsToken;
  readonly "folder": FolderPath;
  readonly "number": number;
  readonly "overlapping": readonly string[];
  readonly "publisher": Publisher;
  readonly "revisionId": RecordId;
  readonly "scripts": number;
  readonly "sentAt": number;
  readonly "state": IncomingState;
  readonly "summary": string;
};

export type IncomingState = "held" | "needs_ack" | "applying" | "failed";

export type Join = {
  readonly "errorCode": ErrorCode | null;
  readonly "folder": FolderPath;
  readonly "present": number;
  readonly "progress": JoinProgress;
  readonly "revisionId": RecordId;
  readonly "total": number;
};

export type JoinProgress = "queued" | "waiting_for_key" | "fetching" | "unavailable" | "writing" | "failed";

export type ManifestProblem = "manifest_missing" | "manifest_unreadable" | "manifest_too_large" | "manifest_not_json" | "manifest_not_object" | "name_missing" | "name_invalid" | "description_invalid" | "ignore_invalid" | "readme_missing" | "too_many_files";

export type OperationId = string;

export type PanelLayout = {
  readonly [key: string]: PanelLayoutEntry;
};

export type PanelLayoutEntry = {
  readonly "collapsed": boolean;
  readonly "width": number;
};

export type PathChange = {
  readonly "change": Change;
  readonly "path": string;
  readonly "script": boolean;
};

export type Preview = {
  readonly "bytes": number;
  readonly "description": string | null;
  readonly "files": number;
  readonly "folder": FolderPath;
  readonly "gitRoot": string | null;
  readonly "name": string | null;
  readonly "newManifest": {
    readonly "suggestedName": string;
    readonly "writesReadme": boolean;
  } | null;
  readonly "possibleSecrets": number;
  readonly "problems": readonly ManifestProblem[];
  readonly "ready": boolean;
  readonly "scripts": number;
  readonly "skills": number;
  readonly "truncated": boolean;
};

export type Publication = {
  readonly "errorCode": ErrorCode | null;
  readonly "kind": "share" | "publish";
  readonly "operationId": OperationId;
  readonly "state": "captured" | "ready" | "admitted" | "committed";
  readonly "waitingForCreator": boolean;
};

export type Publisher = string;

export type RecordId = string;

export type Review = {
  readonly "bytes": number;
  readonly "files": readonly ReviewFile[];
  readonly "folder": FolderPath;
  readonly "folderExists": boolean;
  readonly "gitRoot": string | null;
  readonly "name": string;
  readonly "number": number;
  readonly "revisionId": RecordId;
  readonly "scripts": number;
};

export type ReviewChange = {
  readonly "change": Change;
  readonly "checked": boolean;
  readonly "executable": boolean;
  readonly "path": string;
  readonly "script": boolean;
  readonly "secrets": readonly Finding[];
  readonly "size": number;
};

export type ReviewFile = {
  readonly "checked": boolean;
  readonly "executable": boolean;
  readonly "path": string;
  readonly "script": boolean;
  readonly "secrets": readonly Finding[];
  readonly "size": number;
};

export type Revision = {
  readonly "base": boolean;
  readonly "branch": Branch | null;
  readonly "changesScripts": boolean;
  readonly "fileCount": number;
  readonly "latest": boolean;
  readonly "number": number;
  readonly "parentId": RecordId | null;
  readonly "publisher": Publisher;
  readonly "publisherKey": string;
  readonly "revisionId": RecordId;
  readonly "sentAt": number;
  readonly "signed": boolean;
  readonly "summary": string;
};

export type RevisionRef = {
  readonly "number": number;
  readonly "publisher": Publisher;
  readonly "revisionId": RecordId;
  readonly "sentAt": number;
};

export type Sharing = {
  readonly "baseNumber": number | null;
  readonly "baseRevisionId": RecordId | null;
  readonly "edits": number;
  readonly "enabled": boolean;
  readonly "incoming": Incoming | null;
  readonly "join": Join | null;
  readonly "latest": RevisionRef | null;
  readonly "onLatest": boolean;
  readonly "publication": Publication | null;
  readonly "split": Split | null;
  readonly "state": SharingState;
};

export type SharingState = "private" | "shared" | "available";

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
  readonly "misnamedSkills": number;
  readonly "name": string;
  readonly "outsideSkills": number;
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
  readonly "edited": boolean;
  readonly "folder": string | null;
  readonly "id": SkillSetId;
  readonly "incoming": IncomingState | null;
  readonly "joining": boolean;
  readonly "name": string;
  readonly "problem": FolderProblem | null;
  readonly "revision": number | null;
  readonly "sharing": SharingState;
  readonly "split": boolean;
};

export type Split = {
  readonly "fromNumber": number | null;
  readonly "otherCount": number;
  readonly "others": readonly RevisionRef[];
};

export type UiState = {
  readonly "layout"?: PanelLayout;
};

export type PackageContract = {
  readonly requests: {
    readonly "skillset.acknowledge": { readonly request: {
        readonly "revisionId": RecordId;
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.agent.set": { readonly request: {
        readonly "enabled": boolean;
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.apply.dismiss": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.apply.overwrite": { readonly request: {
        readonly "acknowledgeScripts"?: boolean;
        readonly "editsToken": EditsToken;
        readonly "revisionId": RecordId;
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.create": { readonly request: {
        readonly "confirmGit"?: boolean;
        readonly "description"?: string;
        readonly "name"?: string;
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
        readonly "incoming": readonly PathChange[];
        readonly "incomingNumber": number | null;
        readonly "localEdits": readonly PathChange[];
        readonly "manifestIgnores": readonly IgnorePattern[];
        readonly "symlinks": readonly string[];
        readonly "truncated": boolean;
        readonly "unreadable": readonly string[];
      } };
    readonly "skillset.get": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "sharing": Sharing;
        readonly "skillSet": SkillSetDetail;
      } };
    readonly "skillset.join": { readonly request: {
        readonly "confirmGit"?: boolean;
        readonly "path": FolderPath;
        readonly "revisionId": RecordId;
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "folder": FolderPath;
      } };
    readonly "skillset.join.cancel": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.join.preview": { readonly request: {
        readonly "path": FolderPath;
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "review": Review;
      } };
    readonly "skillset.preview": { readonly request: {
        readonly "path": FolderPath;
      }; readonly response: {
        readonly "preview": Preview;
      } };
    readonly "skillset.publication.cancel": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: Record<string, never> };
    readonly "skillset.publish": { readonly request: {
        readonly "skillSetId": SkillSetId;
        readonly "summary": string;
      }; readonly response: {
        readonly "operationId": OperationId;
      } };
    readonly "skillset.review": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "review": IncomingReview;
      } };
    readonly "skillset.revisions": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "revisions": readonly Revision[];
        readonly "truncated": boolean;
      } };
    readonly "skillset.share": { readonly request: {
        readonly "skillSetId": SkillSetId;
      }; readonly response: {
        readonly "operationId": OperationId;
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
