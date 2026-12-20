// Generated from ui-contract.json by cloudless-contract-types. Do not edit.

export type PanelLayout = {
  readonly [key: string]: PanelLayoutEntry;
};

export type PanelLayoutEntry = {
  readonly "collapsed": boolean;
  readonly "width": number;
};

export type SkillSetSummary = {
  readonly "folder": string | null;
  readonly "id": string;
  readonly "name": string;
};

export type UiState = {
  readonly "layout"?: PanelLayout;
};

export type PackageContract = {
  readonly requests: {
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
    readonly "skillsets.changed": { readonly request: Record<string, never>; readonly event: Record<string, never> };
  };
};
