import {
  adoptPackageStyles,
  createPanelLayout,
  createRememberedState,
  describePackageError,
  installPackageUiKit,
  isAbortError,
  isPackageRequestError,
  typedPackageClient,
  type PackageMountContext,
  type PackageSubscription,
  type PackageUnmount,
} from "@cloudless/package-ui-sdk";

import type {
  IncomingReview,
  PackageContract,
  Preview,
  Review,
  RevisionRef,
  Sharing,
  SkillSetDetail,
  SkillSetSummary,
  UiState,
} from "./contract.generated";
import { mountConfiguration } from "./configuration";
import { renderMarkdown } from "./markdown";
import { PACKAGE_STYLES } from "./styles";
import {
  MANIFEST_EXAMPLE,
  MANIFEST_FIX_HINT,
  MANIFEST_PROBLEM_TEXT,
  descriptionProblem,
  folderProblemText,
  formatSize,
  formatTime,
  hasManifestFileProblem,
  incomingChangeText,
  joinProgressText,
  localChangeText,
  misnamedSkillsText,
  nameProblem,
  outsideSkillsText,
  overwriteText,
  PAGE_TEXT,
  pathExistsText,
  plural,
  refusalText,
  splitText,
} from "./text";

type Requests = PackageContract["requests"];
type FilesResponse = Requests["skillset.files"]["response"];
type RevisionsResponse = Requests["skillset.revisions"]["response"];

/** The longest publish summary, in characters. */
export const SUMMARY_MAX_CHARS = 280;

/** The largest remembered UI state this UI sends, in compact JSON bytes. */
export const UI_STATE_MAX_BYTES = 16_384;

/** The tabs of a selected skill set, in order. */
export const TABS = Object.freeze([
  { id: "readme", label: "README" },
  { id: "skills", label: PAGE_TEXT.skillsTab },
  { id: "files", label: "Files" },
  { id: "revisions", label: "Revisions" },
  { id: "settings", label: "Settings" },
] as const);

export type TabId = (typeof TABS)[number]["id"];

const svg = (tag: string, attributes: Record<string, string>): SVGElement => {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  return node;
};

/** A 16-pixel icon drawn with strokes in the current text color. */
function icon(path: string): SVGElement {
  const drawing = svg("svg", { viewBox: "0 0 16 16", width: "16", height: "16", "aria-hidden": "true", focusable: "false" });
  drawing.append(svg("path", { d: path, stroke: "currentColor", "stroke-width": "1.5", "stroke-linecap": "round", fill: "none" }));
  return drawing;
}
const closeIcon = (): SVGElement => icon("M4 4l8 8M12 4l-8 8");
const plusIcon = (): SVGElement => icon("M8 3v10M3 8h10");

/** The sharing mark the Exhibits Package uses for a shared item: a cloud with a check, 16 pixels. */
function sharedMark(): HTMLElement {
  const mark = element("span", "shared-icon");
  mark.setAttribute("role", "img");
  mark.setAttribute("aria-label", PAGE_TEXT.sharedMark);
  mark.title = PAGE_TEXT.sharedMark;
  const drawing = svg("svg", {
    viewBox: "0 0 24 24", width: "16", height: "16", fill: "none", stroke: "currentColor", "stroke-width": "2",
    "stroke-linecap": "round", "stroke-linejoin": "round", "aria-hidden": "true", focusable: "false",
  });
  drawing.append(svg("path", { d: "M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z" }), svg("path", { d: "m9 14 2 2 4-4" }));
  mark.append(drawing);
  return mark;
}

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className !== "") node.className = className;
  if (text !== "") node.textContent = text;
  return node;
}

/** The button styles the other Packages use: one primary (accent) button per view, the rest secondary. */
const PRIMARY = "cloudless-control cloudless-control--primary";
const SECONDARY = "cloudless-control cloudless-control--secondary";

function button(label: string, onClick: () => void, className = SECONDARY): HTMLButtonElement {
  const node = element("button", className, label);
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

/** The form that maps a folder: to a new skill set, or to an unmapped one again. */
type AddState = {
  /** The unmapped skill set this maps a folder to, or `null` for a new one. */
  skillSetId: string | null;
  path: string;
  preview: Preview | null;
  confirmGit: boolean;
  /** The name and description for the skillset.json Cloudless creates, when the folder has none. */
  name: string;
  description: string;
  busy: boolean;
  error: string;
};

/** The form that joins a shared skill set into an empty or new folder. */
type JoinState = {
  skillSetId: string;
  path: string;
  review: Review | null;
  confirmGit: boolean;
  busy: boolean;
  error: string;
};

/**
 * An open dialog: the share confirmation, the publish summary, the review of an incoming
 * revision whose scripts change, or the confirmation that overwrites local edits.
 */
type Dialog =
  | { kind: "share"; busy: boolean }
  | { kind: "publish"; summary: string; busy: boolean }
  | { kind: "review"; review: IncomingReview | null; busy: boolean }
  | { kind: "overwrite"; review: IncomingReview | null; busy: boolean };

const SHARING_LABEL = { private: "Private", shared: "Shared", available: "Available" } as const;

const revisionByline = (revision: RevisionRef): string => `revision ${revision.number} by ${revision.publisher}`;

const SKILL_PROBLEM_TEXT = {
  front_matter_missing: "SKILL.md has no front matter.",
  name_missing: "SKILL.md front matter has no name.",
  description_missing: "SKILL.md front matter has no description.",
  unreadable: "SKILL.md cannot be read.",
} as const;

const DANGER = `${SECONDARY} is-danger`;

const unmappedText = (lastFolder: string | null): string =>
  lastFolder === null ? "Not mapped to a folder." : `Not mapped to a folder. The files are still in ${lastFolder}.`;

/**
 * Mounts the Skill Sets page, layout A: the skill sets in a left panel, and the selected one in
 * the main view with its header, a message area and the README, Skills, Files, Revisions and Settings
 * tabs. The + in the panel header adds a skill set from a folder.
 *
 * It returns its unmount synchronously, before the first request answers, so the Shell can take
 * the mount down while a request is still in flight. The panel layout is remembered in the
 * Backend's memory through `skillsets.ui_state.*`, so it survives a Package switch.
 *
 * The `settings` view is the read-only Configuration page instead (`configuration.ts`).
 */
export function mount(context: PackageMountContext): PackageUnmount {
  // The Shell shows the settings view in the Package page's Configuration tab.
  if (context.view === "settings") return mountConfiguration(context);
  const client = typedPackageClient<PackageContract>(context.client);
  const cleanupKit = installPackageUiKit(context.root);
  const cleanupStyles = adoptPackageStyles(context.root, PACKAGE_STYLES);

  let skillSets: readonly SkillSetSummary[] = [];
  let loaded = false;
  let selectedId: string | null = null;
  let detail: SkillSetDetail | null = null;
  let files: FilesResponse | null = null;
  let sharing: Sharing | null = null;
  let revisions: RevisionsResponse | null = null;
  let dialog: Dialog | null = null;
  let joining: JoinState | null = null;
  let tab: TabId = "readme";
  /** The Files tab shows only the local edits. */
  let onlyEdits = false;
  let adding: AddState | null = null;
  let confirmingUnmap = false;
  /** State messages the person closed, so one stays closed until its state changes. */
  const closed = new Set<string>();
  let unmounted = false;
  /** Increases with every detail load, so a late answer for an older selection is dropped. */
  let generation = 0;
  let picker: PackageSubscription | null = null;

  // ----- left panel: the list -----
  const list = element("div", "skill-set-list");
  list.setAttribute("role", "list");
  list.setAttribute("aria-label", "Skill sets");
  const addButton = element("button", "icon-button");
  addButton.type = "button";
  addButton.title = "Add a skill set from a folder";
  addButton.setAttribute("aria-label", "Add skill set");
  addButton.append(plusIcon());
  addButton.addEventListener("click", () => openAdd(null, ""));

  // ----- main view -----
  const main = element("section", "skill-set-main");
  const header = element("header", "skill-set-header");
  const title = element("h1");
  const status = element("p", "skill-set-status");
  const headerText = element("div", "header-text");
  headerText.append(title, status);
  const headerActions = element("div", "header-actions");
  header.append(headerText, headerActions);
  const dialogPanel = element("div", "dialog-panel");
  const joinPanel = element("section", "add-panel join-panel");
  joinPanel.setAttribute("aria-label", "Join a shared skill set");

  const messages = element("div", "messages");
  messages.setAttribute("aria-live", "polite");
  const stateMessages = element("div", "message-group");
  const errorMessages = element("div", "message-group");
  messages.append(stateMessages, errorMessages);

  const tabs = element("div", "tabs");
  tabs.setAttribute("role", "tablist");
  tabs.setAttribute("aria-label", "Skill set");
  const tabButtons = new Map<TabId, HTMLButtonElement>();
  for (const { id, label } of TABS) {
    const tabButton = button(label, () => {
      tab = id;
      onlyEdits = false;
      confirmingUnmap = false;
      render();
    }, "tab");
    tabButton.id = `tab-${id}`;
    tabButton.dataset.tab = id;
    tabButton.setAttribute("role", "tab");
    tabButton.setAttribute("aria-controls", "tab-panel");
    tabButtons.set(id, tabButton);
    tabs.append(tabButton);
  }
  const tabPanel = element("div", "tab-panel");
  tabPanel.id = "tab-panel";
  tabPanel.setAttribute("role", "tabpanel");

  const addPanel = element("section", "add-panel");
  addPanel.setAttribute("aria-label", "Add a skill set");

  const empty = element("div", "empty-state");
  empty.append(
    element("h2", "", "No skill sets yet"),
    element(
      "p",
      "cloudless-help",
      "A skill set is a folder of agent skills, scripts and assets, with a skillset.json and a README.md at the top. Once you add one, it is listed here.",
    ),
    button("Add a skill set", () => openAdd(null, ""), PRIMARY),
  );

  main.append(header, messages, dialogPanel, addPanel, joinPanel, tabs, tabPanel, empty);

  /** A message above the tabs. It stays until the person closes it with its X. */
  const message = (
    text: string,
    tone: "error" | "info" | "warning",
    onClose: (node: HTMLElement) => void,
    actions: readonly HTMLElement[] = [],
  ): HTMLElement => {
    const node = element("div", `message message--${tone}`);
    node.setAttribute("role", tone === "error" ? "alert" : "status");
    const body = element("div", "message-body");
    body.append(element("p", "", text));
    if (actions.length > 0) {
      const row = element("div", "message-actions");
      row.append(...actions);
      body.append(row);
    }
    const close = element("button", "message-close");
    close.type = "button";
    close.setAttribute("aria-label", "Close message");
    close.title = "Close";
    close.append(closeIcon());
    close.addEventListener("click", () => onClose(node));
    node.append(body, close);
    return node;
  };

  const fail = (error: unknown): void => {
    if (unmounted || isAbortError(error)) return;
    errorMessages.append(message(refusalText(error, describePackageError(error)), "error", (node) => node.remove()));
  };

  // ----- the list -----
  const badges = (skillSet: SkillSetSummary): HTMLElement => {
    const row = element("span", "badges");
    const badge = (text: string, tone: string) => row.append(element("span", `badge ${tone}`, text));
    if (skillSet.joining) badge("Joining", "badge--muted");
    else if (skillSet.sharing === "available") badge("Available", "badge--muted");
    else if (skillSet.folder === null) badge("No folder", "badge--muted");
    else if (skillSet.problem === "folder_missing") badge("Folder missing", "badge--warn");
    else if (skillSet.problem !== null) badge("Needs attention", "badge--warn");
    else if (skillSet.sharing === "shared") row.append(sharedMark());
    else badge(SHARING_LABEL[skillSet.sharing], "badge--muted");
    if (skillSet.incoming === "held") badge("Held", "badge--warn");
    else if (skillSet.incoming === "needs_ack") badge("Scripts", "badge--warn");
    else if (skillSet.incoming === "failed") badge("Not applied", "badge--warn");
    else if (skillSet.incoming === "applying") badge("Applying", "badge--muted");
    if (skillSet.split) badge("Split", "badge--warn");
    if (skillSet.edited && skillSet.incoming !== "held") badge("Edited", "badge--muted");
    if (skillSet.revision !== null) badge(`Revision ${skillSet.revision}`, "badge--muted");
    return row;
  };

  const renderList = (): void => {
    list.replaceChildren();
    if (loaded && skillSets.length === 0) {
      list.append(element("p", "cloudless-help list-empty", "No skill sets yet."));
      return;
    }
    for (const skillSet of skillSets) {
      const row = element("button", "list-row");
      row.type = "button";
      row.dataset.id = skillSet.id;
      row.setAttribute("role", "listitem");
      if (skillSet.id === selectedId && adding === null) {
        row.classList.add("is-current");
        row.setAttribute("aria-current", "true");
      }
      const text = element("span", "list-main");
      text.append(
        element("span", "list-title", skillSet.name),
        element(
          "span",
          "list-meta",
          skillSet.agentEnabled ? `${SHARING_LABEL[skillSet.sharing]} · Agent` : SHARING_LABEL[skillSet.sharing],
        ),
      );
      row.append(text, badges(skillSet));
      row.addEventListener("click", () => select(skillSet.id));
      list.append(row);
    }
  };

  // ----- README -----
  const renderReadme = (selected: SkillSetDetail): HTMLElement[] => {
    if (selected.folder === null) return [element("p", "cloudless-help", unmappedText(selected.lastFolder))];
    if (selected.readme === null) return [element("p", "cloudless-help", "README.md cannot be read right now.")];
    const article = element("article", "readme");
    // markdown-it escapes raw HTML and keeps only http, https and relative links (D3).
    article.innerHTML = renderMarkdown(selected.readme.markdown);
    const parts: HTMLElement[] = [article];
    if (selected.readme.truncated) {
      parts.push(element("p", "cloudless-help", "README.md is longer than 256 KiB; the rest is not shown."));
    }
    return parts;
  };

  // ----- Skills -----
  /** Each skill like a Configuration group: its name on the left, its description on the right. */
  const renderSkills = (selected: SkillSetDetail): HTMLElement[] => {
    if (selected.folder === null) return [element("p", "cloudless-help", unmappedText(selected.lastFolder))];
    if (selected.skills.length === 0) return [element("p", "cloudless-help", PAGE_TEXT.noSkills)];
    const items = element("ul", "skill-list");
    for (const skill of selected.skills) {
      const item = element("li", "skill-row");
      const head = element("div", "skill-head");
      head.append(element("span", "skill-name", skill.name), element("code", "skill-path", skill.path));
      const body = element("div", "skill-body");
      if (skill.description !== null) body.append(element("p", "skill-description", skill.description));
      if (skill.problem !== null) body.append(element("p", "skill-problem", SKILL_PROBLEM_TEXT[skill.problem]));
      item.append(head, body);
      items.append(item);
    }
    return [items];
  };

  // ----- Files -----
  const renderFiles = (selected: SkillSetDetail): HTMLElement[] => {
    if (selected.folder === null) {
      return [element("p", "cloudless-help", "Not mapped to a folder, so there are no files to show.")];
    }
    if (files === null) return [element("p", "cloudless-help", "Loading files…")];
    const edits = new Map(files.localEdits.map((change) => [change.path, change]));
    const incoming = new Map(files.incoming.map((change) => [change.path, change]));
    const changeTags = (path: string, tags: HTMLElement): void => {
      const local = edits.get(path);
      if (local !== undefined) tags.append(element("span", "tag tag--local", localChangeText(local.change)));
      const coming = incoming.get(path);
      if (coming !== undefined && files?.incomingNumber != null) {
        const tag = element("span", "tag tag--incoming", incomingChangeText(coming.change, files.incomingNumber));
        tag.title = `Revision ${files.incomingNumber} ${coming.change === "mode" ? "changes the executable flag of" : coming.change} this file.`;
        tags.append(tag);
      }
    };
    const parts: HTMLElement[] = [];
    if (onlyEdits) {
      const line = element("p", "filter-line", "Showing your edits only · ");
      line.append(button("Show all files", () => {
        onlyEdits = false;
        render();
      }, "link-button"));
      parts.push(line);
    }
    const table = element("table", "file-table");
    const head = element("thead");
    const headRow = element("tr");
    headRow.append(element("th", "", "Path"), element("th", "", ""), element("th", "size", "Size"));
    head.append(headRow);
    const body = element("tbody");
    for (const file of files.files) {
      if (onlyEdits && !edits.has(file.path)) continue;
      const row = element("tr");
      row.dataset.path = file.path;
      if (edits.has(file.path)) row.classList.add("is-local");
      const tags = element("td", "tags");
      changeTags(file.path, tags);
      if (file.script) {
        const tag = element("span", "tag tag--script", "script");
        tag.title = file.executable ? "Script: the file is executable" : "Script: a script file type";
        tags.append(tag);
      }
      if (file.secrets.length > 0) {
        const tag = element("span", "tag tag--secret", "possible secret");
        tag.title = file.secrets.map((finding) => `Line ${finding.line}: ${finding.label}`).join("\n");
        tags.append(tag);
      }
      row.append(element("td", "path", file.path), tags, element("td", "size", formatSize(file.size)));
      body.append(row);
    }
    // Paths that are not in the folder: removed here, or added by the incoming revision.
    const listed = new Set(files.files.map((file) => file.path));
    const absent = [...new Set([...edits.keys(), ...(onlyEdits ? [] : incoming.keys())])]
      .filter((path) => !listed.has(path))
      .sort();
    for (const path of absent) {
      const row = element("tr", edits.has(path) ? "is-local is-absent" : "is-absent");
      row.dataset.path = path;
      const tags = element("td", "tags");
      changeTags(path, tags);
      row.append(element("td", "path", path), tags, element("td", "size", "—"));
      body.append(row);
    }
    if (files.files.length === 0 && absent.length === 0) {
      const row = element("tr");
      const cell = element("td", "cloudless-help", "No files.");
      cell.colSpan = 3;
      row.append(cell);
      body.append(row);
    }
    table.append(head, body);
    parts.push(table);

    const scripts = files.files.filter((file) => file.script).length;
    const secrets = files.files.filter((file) => file.secrets.length > 0).length;
    const bytes = files.files.reduce((total, file) => total + file.size, 0);
    const foot = element("p", "foot");
    foot.append(
      `${plural(files.files.length, "file")} · ${plural(scripts, "script")} · ${plural(secrets, "possible secret")} · ${formatSize(bytes)} · ignored by default: `,
    );
    for (const pattern of files.defaultIgnores) foot.append(element("code", "", pattern), " ");
    if (files.manifestIgnores.length > 0) {
      foot.append("· also ignored by skillset.json: ");
      for (const pattern of files.manifestIgnores) foot.append(element("code", "", pattern), " ");
    }
    if (files.ignored > 0) foot.append(`· ${plural(files.ignored, "entry", "entries")} ignored`);
    parts.push(foot);
    if (files.symlinks.length > 0) {
      parts.push(element("p", "foot", `Symbolic links, listed and not followed: ${files.symlinks.join(", ")}`));
    }
    if (files.unreadable.length > 0) {
      parts.push(element("p", "foot foot--warn", `Could not be read: ${files.unreadable.join(", ")}`));
    }
    if (files.truncated) {
      parts.push(element("p", "foot foot--warn", "Not every file is listed: the folder holds more than a skill set may."));
    }
    return parts;
  };

  // ----- Settings -----
  const renderSettings = (selected: SkillSetDetail): HTMLElement[] => {
    const agent = element("label", "switch-row");
    const checkbox = element("input", "skillsets-check");
    checkbox.type = "checkbox";
    checkbox.checked = selected.agentEnabled;
    checkbox.addEventListener("change", () => {
      const enabled = checkbox.checked;
      checkbox.disabled = true;
      void client
        .request("skillset.agent.set", { skillSetId: selected.id, enabled }, { signal: pending.signal })
        .then(() => loadDetail())
        .catch((error: unknown) => {
          checkbox.checked = !enabled;
          checkbox.disabled = false;
          fail(error);
        });
    });
    const agentText = element("span");
    agentText.append(
      element("strong", "", "In-app Agent can use this skill set"),
      element(
        "span",
        "cloudless-help setting-help",
        "Applies to Agents that have the Skill Sets Ports turned on. External agents read the folder directly.",
      ),
    );
    agent.append(checkbox, agentText);

    const folderRow = element("div", "setting-row");
    const folderText = element("div");
    folderText.append(element("strong", "", "Folder"));
    if (selected.folder !== null) folderText.append(element("code", "setting-value", selected.folder));
    else folderText.append(element("span", "cloudless-help setting-help", unmappedText(selected.lastFolder)));
    folderText.append(element(
      "span",
      "cloudless-help setting-help",
      `Unmapping this skill set, or uninstalling ${context.package.displayName}, leaves the files on disk.`,
    ));
    folderRow.append(folderText);
    if (selected.folder === null) {
      folderRow.append(button("Map a folder", () => openAdd(selected.id, selected.lastFolder ?? "")));
    } else if (!confirmingUnmap) {
      folderRow.append(button("Unmap folder", () => {
        confirmingUnmap = true;
        render();
      }));
    }
    const parts: HTMLElement[] = [agent, folderRow];
    if (selected.folder !== null && confirmingUnmap) {
      const confirm = element("div", "confirm");
      confirm.setAttribute("role", "group");
      confirm.setAttribute("aria-label", "Unmap folder");
      confirm.append(element(
        "p",
        "",
        `Unmap ${selected.name}? The files stay in ${selected.folder}. Cloudless stops watching the folder, and you can map it again later.`,
      ));
      const actions = element("div", "confirm-actions");
      actions.append(
        button("Cancel", () => {
          confirmingUnmap = false;
          render();
        }),
        button("Unmap", () => void unmap(selected.id)),
      );
      confirm.append(actions);
      parts.push(confirm);
    }
    const sharingRow = element("div", "setting-row");
    const sharingText = element("div");
    sharingText.append(
      element("strong", "", "Sharing"),
      element(
        "span",
        "cloudless-help setting-help",
        sharingState(selected) === "shared"
          ? "Shared with the Workspace. Members keep every revision they receive."
          : "Private to you. Only agents on this computer can use it.",
      ),
    );
    // Read-only: Share and Publish are at the top right.
    sharingRow.append(sharingText);
    parts.push(sharingRow);
    return parts;
  };

  // ----- Add a skill set -----
  const renderAdd = (state: AddState): void => {
    addPanel.replaceChildren();
    addPanel.append(
      element("h2", "", state.skillSetId === null ? "Add a skill set from a folder" : "Map a folder"),
      element(
        "p",
        "cloudless-help",
        state.skillSetId === null
          ? "Choose a folder on this computer. It may already hold content. If it has no skillset.json at the top, Cloudless creates one with the name you give. The skill set stays private to you."
          : "Choose a folder on this computer. It may already hold content. It needs a skillset.json with a name, and a README.md, at the top. The skill set stays private to you.",
      ),
    );
    const chooseRow = element("div", "add-row");
    // Choosing the folder is the next step until there is a preview; then adding it is.
    const chooseButton = button("Choose folder…", () => void choose(), state.preview === null ? PRIMARY : SECONDARY);
    chooseButton.disabled = state.busy;
    chooseRow.append(chooseButton);
    const field = element("label", "cloudless-field add-path", "Folder path");
    const input = element("input", "cloudless-input");
    input.type = "text";
    input.placeholder = "/absolute/path/to/folder";
    input.spellcheck = false;
    input.value = state.path;
    input.setAttribute("aria-label", "Folder path");
    input.addEventListener("input", () => {
      state.path = input.value;
      if (state.preview !== null) {
        state.preview = null;
        state.confirmGit = false;
        render();
        addPanel.querySelector<HTMLInputElement>("input.cloudless-input")?.focus();
      }
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") void preview();
    });
    field.append(input);
    const previewButton = button("Preview", () => void preview());
    previewButton.disabled = state.busy;
    const pathRow = element("div", "add-row");
    pathRow.append(field, previewButton);
    addPanel.append(chooseRow, pathRow);
    if (state.error !== "") {
      const error = element("p", "add-error", state.error);
      error.setAttribute("role", "alert");
      addPanel.append(error);
    }
    const found = state.preview;
    // A new skill set from a folder that lacks only its skillset.json: Cloudless writes it.
    const offer = state.skillSetId === null ? found?.newManifest ?? null : null;
    if (found !== null) {
      const summary = element("div", "preview");
      summary.setAttribute("aria-label", "Preview");
      summary.append(element("code", "preview-folder", found.folder));
      if (found.name !== null) summary.append(element("p", "preview-name", found.name));
      if (found.description !== null) summary.append(element("p", "cloudless-help", found.description));
      summary.append(element(
        "p",
        "cloudless-help",
        `${plural(found.files, "file")} · ${plural(found.scripts, "script")} · ${plural(found.skills, "skill")} · ${plural(found.possibleSecrets, "possible secret")} · ${formatSize(found.bytes)}`,
      ));
      if (offer !== null) {
        summary.append(element("p", "", "This folder has no skillset.json yet."), ...namingFields(state, offer.writesReadme, () => sync()));
      } else if (found.problems.length > 0) {
        const problems = element("ul", "preview-problems");
        for (const problem of found.problems) problems.append(element("li", "", MANIFEST_PROBLEM_TEXT[problem]));
        summary.append(element("p", "preview-refusal", "This folder is not a skill set yet:"), problems);
        if (hasManifestFileProblem(found.problems)) {
          const hint = element("p", "cloudless-help preview-hint", `${MANIFEST_FIX_HINT} `);
          hint.append(element("code", "", MANIFEST_EXAMPLE));
          summary.append(hint);
        }
      }
      if (found.gitRoot !== null) {
        const warning = element("label", "git-warning");
        const confirm = element("input", "skillsets-check");
        confirm.type = "checkbox";
        confirm.checked = state.confirmGit;
        confirm.addEventListener("change", () => {
          state.confirmGit = confirm.checked;
          render();
        });
        warning.append(confirm, ` This folder is inside the git working tree ${found.gitRoot}. Map it anyway.`);
        summary.append(warning);
      }
      addPanel.append(summary);
    }
    const actions = element("div", "add-row");
    const create = button(
      state.skillSetId === null ? "Add skill set" : "Map folder",
      () => void createSkillSet(),
      state.preview === null ? SECONDARY : PRIMARY,
    );
    // A disabled button always says why, next to it.
    const reason = element("p", "cloudless-help add-reason");
    reason.id = "add-reason";
    reason.setAttribute("aria-live", "polite");
    const sync = () => {
      const why = addBlocked(state);
      create.disabled = why !== "";
      reason.textContent = why;
      reason.hidden = why === "";
      if (why === "") create.removeAttribute("aria-describedby");
      else create.setAttribute("aria-describedby", reason.id);
    };
    sync();
    actions.append(button("Cancel", () => closeAdd()), create, reason);
    addPanel.append(actions);
  };

  /** The Name and Description fields for the skillset.json Cloudless creates, and what it writes. */
  const namingFields = (state: AddState, writesReadme: boolean, changed: () => void): HTMLElement[] => {
    const nameField = element("label", "cloudless-field", "Name");
    const name = element("input", "cloudless-input add-name");
    name.type = "text";
    name.value = state.name;
    name.required = true;
    name.setAttribute("aria-label", "Name");
    name.addEventListener("input", () => {
      state.name = name.value;
      changed();
    });
    nameField.append(name);
    const descriptionField = element("label", "cloudless-field", "Description (optional)");
    const description = element("textarea", "cloudless-input add-description");
    description.rows = 3;
    description.value = state.description;
    description.setAttribute("aria-label", "Description");
    description.addEventListener("input", () => {
      state.description = description.value;
      changed();
    });
    descriptionField.append(description);
    const explain = writesReadme
      ? "Cloudless will create skillset.json in this folder with this name. The folder has no README.md either, so Cloudless will also create a short one: a heading with the name, then the description."
      : "Cloudless will create skillset.json in this folder with this name.";
    return [nameField, descriptionField, element("p", "cloudless-help add-explain", explain)];
  };

  /** Why the Add (or Map) button cannot be used now, or "" when it can. */
  const addBlocked = (state: AddState): string => {
    const found = state.preview;
    if (found === null) return state.busy ? "Checking the folder…" : "Preview the folder first.";
    if (state.busy) return state.skillSetId === null ? "Adding the skill set…" : "Mapping the folder…";
    const offer = state.skillSetId === null ? found.newManifest : null;
    if (offer !== null) {
      const problem = nameProblem(state.name) ?? descriptionProblem(state.description);
      if (problem !== null) return problem;
    } else if (!found.ready) {
      return hasManifestFileProblem(found.problems)
        ? "Fix skillset.json as described above, then Preview again."
        : "Fix the problems above, then Preview again.";
    }
    if (found.gitRoot !== null && !state.confirmGit) return "Confirm the git working tree warning above first.";
    return "";
  };

  // ----- sharing -----
  const sharingState = (selected: SkillSetDetail): Sharing["state"] =>
    sharing !== null && detail?.id === selected.id ? sharing.state : "private";

  /** Share or Publish, when this skill set can do one now, in the given style. */
  const sharingAction = (selected: SkillSetDetail, className = SECONDARY): HTMLButtonElement | null => {
    if (sharing === null || !sharing.enabled || sharing.publication !== null || sharing.join !== null) return null;
    if (selected.folder === null || selected.problem !== null || dialog !== null) return null;
    if (sharing.state === "private") {
      return button("Share…", () => {
        dialog = { kind: "share", busy: false };
        render();
      }, className);
    }
    if (sharing.state === "shared") {
      return button("Publish…", () => {
        dialog = { kind: "publish", summary: "", busy: false };
        render();
        dialogPanel.querySelector<HTMLInputElement>("input.cloudless-input")?.focus();
      }, className);
    }
    return null;
  };

  /** What publishing on the latest does to a split. */
  const resolvesText = (split: Sharing["split"]): string => {
    const other = split?.others[0];
    if (split === null || other === undefined) return "";
    if (split.otherCount === 1) return ` This resolves the split with ${other.publisher}'s revision ${other.number}.`;
    return split.otherCount > 16
      ? ` This closes the 16 newest of the ${split.otherCount} other branches.`
      : ` This resolves the split with ${split.otherCount} other branches.`;
  };

  const renderDialog = (selected: SkillSetDetail | null): void => {
    dialogPanel.replaceChildren();
    if (dialog === null || selected === null || sharing === null) return;
    const open = dialog;
    const box = element("div", "confirm");
    box.setAttribute("role", "group");
    const actions = element("div", "confirm-actions");
    const cancel = button("Cancel", () => {
      dialog = null;
      render();
    });
    if (open.kind === "share") {
      box.setAttribute("aria-label", "Share");
      box.append(
        element("h2", "", `Share ${selected.name} with the Workspace?`),
        element(
          "p",
          "",
          "Everyone in this Workspace gets a copy of every file, signed with your key. Sharing can't be undone. Members keep every revision they receive. You can stop publishing later.",
        ),
      );
      const confirm = button("Share", () => void share(selected.id), PRIMARY);
      confirm.disabled = open.busy;
      actions.append(cancel, confirm);
    } else if (open.kind === "review" || open.kind === "overwrite") {
      renderIncomingDialog(box, actions, open, selected);
    } else {
      const latest = sharing.latest;
      const next = (latest?.number ?? 0) + 1;
      box.setAttribute("aria-label", "Publish");
      box.append(
        element("h2", "", `Publish revision ${next} of ${selected.name}`),
        element(
          "p",
          "cloudless-help",
          `${latest === null ? "" : `Based on ${revisionByline(latest)}. `}Signed with your key and sent to everyone in the Workspace.${resolvesText(sharing.split)}`,
        ),
      );
      const field = element("label", "cloudless-field", "Summary");
      const input = element("input", "cloudless-input");
      input.type = "text";
      input.value = open.summary;
      input.placeholder = "What changed, in one line";
      input.setAttribute("aria-label", "Summary");
      const count = element("span", "cloudless-help summary-count");
      const publish = button("Publish", () => void publishRevision(selected.id), PRIMARY);
      const update = () => {
        const length = [...open.summary.trim()].length;
        count.textContent = `${[...open.summary].length} / ${SUMMARY_MAX_CHARS}`;
        count.classList.toggle("is-over", [...open.summary].length > SUMMARY_MAX_CHARS);
        publish.disabled = open.busy || length === 0 || [...open.summary].length > SUMMARY_MAX_CHARS;
      };
      input.addEventListener("input", () => {
        open.summary = input.value;
        update();
      });
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter" && !publish.disabled) void publishRevision(selected.id);
      });
      update();
      field.append(input);
      box.append(field, count);
      actions.append(cancel, publish);
    }
    box.append(actions);
    dialogPanel.append(box);
  };

  /** One row of a review list: the path, how it changes, and its marks. */
  const reviewItem = (path: string, tags: readonly HTMLElement[], script: boolean): HTMLElement => {
    const item = element("li", script ? "is-script" : "");
    item.append(element("code", "", path), ...tags);
    return item;
  };

  /** The review of an incoming revision, or the confirmation that overwrites local edits. */
  const renderIncomingDialog = (
    box: HTMLElement,
    actions: HTMLElement,
    open: Extract<Dialog, { kind: "review" | "overwrite" }>,
    selected: SkillSetDetail,
  ): void => {
    const notNow = button(open.kind === "review" ? "Not now" : "Cancel", () => {
      dialog = null;
      render();
    });
    const review = open.review;
    box.setAttribute("aria-label", open.kind === "review" ? "Review revision" : "Overwrite your edits");
    if (review === null) {
      box.append(element("p", "cloudless-help", "Loading the changes…"));
      actions.append(notNow);
      return;
    }
    const scripts = review.changes.filter((change) => change.script);
    const changeList = (changes: typeof review.changes): HTMLElement => {
      const list = element("ul", "review-list");
      for (const change of changes) {
        const tags: HTMLElement[] = [element("span", "tag tag--incoming", change.change === "mode" ? "flag changed" : change.change)];
        if (change.script) tags.push(element("span", "tag tag--script", "script"));
        const item = reviewItem(change.path, tags, change.script);
        for (const finding of change.secrets) {
          item.append(element("p", "secret-line", `Possible secret on line ${finding.line}: ${finding.label}`));
        }
        list.append(item);
      }
      return list;
    };
    if (open.kind === "review") {
      box.append(
        element("h2", "", `Review revision ${review.number} of ${selected.name}`),
        element(
          "p",
          "cloudless-help",
          `From ${review.publisher}, sent ${formatTime(review.sentAt)} · signed${review.summary === "" ? "" : ` · “${review.summary}”`}`,
        ),
        element(
          "p",
          "",
          `These files will change in ${review.folder}, which is based on revision ${review.baseNumber}. Scripts run on your computer when an agent uses them.`,
        ),
        changeList(review.changes),
      );
      if (review.changes.some((change) => !change.checked)) {
        box.append(element("p", "foot", "Files not downloaded yet were not checked for possible secrets."));
      }
      box.append(element(
        "p",
        "cloudless-help",
        "Open the files in your editor to read them in full. The revision is not applied until you acknowledge it.",
      ));
      const confirm = button("Acknowledge and apply", () => void acknowledge(selected.id, review.revisionId), PRIMARY);
      confirm.disabled = open.busy;
      actions.append(notNow, confirm);
      return;
    }
    box.append(
      element("h2", "", `Apply revision ${review.number} and overwrite your edits?`),
      element(
        "p",
        "",
        `Your ${plural(review.edits.length, "unpublished change")} in ${review.folder} will be lost. Ignored files, such as .env, stay as they are.`,
      ),
    );
    const edits = element("ul", "review-list");
    for (const edit of review.edits) {
      edits.append(reviewItem(edit.path, [element("span", "tag tag--local", overwriteText(edit))], false));
    }
    box.append(edits);
    if (scripts.length > 0 && !review.acknowledged) {
      box.append(
        element(
          "p",
          "foot foot--warn",
          `Revision ${review.number} from ${review.publisher} also changes ${plural(scripts.length, "script")}. Overwriting acknowledges them:`,
        ),
        changeList(scripts),
      );
    }
    const confirm = button("Overwrite and apply", () => void overwrite(selected.id, review), DANGER);
    confirm.disabled = open.busy;
    actions.append(notNow, confirm);
  };

  const renderRevisions = (selected: SkillSetDetail): HTMLElement[] => {
    if (sharingState(selected) === "private") {
      return [element("p", "cloudless-help", "Not shared yet, so there are no revisions. Your files are only on this computer.")];
    }
    if (revisions === null) return [element("p", "cloudless-help", "Loading…")];
    if (revisions.revisions.length === 0) {
      return [element("p", "cloudless-help", "No revisions have arrived yet.")];
    }
    const numbers = new Map(revisions.revisions.map((revision) => [revision.revisionId, revision.number]));
    const listing = element("ol", "revision-list");
    for (const revision of revisions.revisions) {
      const item = element("li", revision.branch === null ? "revision" : "revision is-branch");
      item.dataset.revision = String(revision.number);
      const head = element("div", "revision-head");
      head.append(element("strong", "", `Revision ${revision.number}`));
      if (revision.latest) head.append(element("span", "badge badge--muted", "Latest"));
      if (revision.branch === "other") head.append(element("span", "badge badge--muted", "Other branch"));
      else if (revision.branch === "merged") head.append(element("span", "badge badge--muted", "Merged branch"));
      if (revision.base) head.append(element("span", "badge badge--muted", "Your copy"));
      item.append(head);
      if (revision.summary !== "") item.append(element("p", "revision-summary", revision.summary));
      const parentNumber = revision.parentId === null ? undefined : numbers.get(revision.parentId);
      const meta = [
        `Sent ${formatTime(revision.sentAt)}`,
        `by ${revision.publisher}`,
        ...(parentNumber === undefined ? [] : [`based on revision ${parentNumber}`]),
        plural(revision.fileCount, "file"),
      ];
      const line = element("p", "revision-meta", meta.join(" · "));
      if (revision.changesScripts) line.append(" ", element("span", "tag tag--script", "changes scripts"));
      if (revision.signed) {
        const signed = element("span", "tag", "signed");
        signed.title = `Signed by key ${revision.publisherKey}`;
        line.append(" ", signed);
      }
      item.append(line);
      listing.append(item);
    }
    const parts: HTMLElement[] = [listing];
    if (revisions.truncated) parts.push(element("p", "foot", "Older revisions are not listed."));
    return parts;
  };

  const renderJoin = (state: JoinState, name: string): void => {
    joinPanel.replaceChildren();
    const latest = sharing?.latest ?? null;
    joinPanel.append(
      element("h2", "", `Join ${name}`),
      element(
        "p",
        "cloudless-help",
        `${latest === null ? "" : `The latest is ${revisionByline(latest)}, sent ${formatTime(latest.sentAt)}. `}Choose an empty folder, or a new one that Cloudless creates. You review the files before anything is downloaded.`,
      ),
    );
    const chooseRow = element("div", "add-row");
    const chooseButton = button("Choose folder…", () => void choose(), state.review === null ? PRIMARY : SECONDARY);
    chooseButton.disabled = state.busy;
    chooseRow.append(chooseButton);
    const field = element("label", "cloudless-field add-path", "Folder path");
    const input = element("input", "cloudless-input");
    input.type = "text";
    input.placeholder = "/absolute/path/to/empty-or-new-folder";
    input.spellcheck = false;
    input.value = state.path;
    input.setAttribute("aria-label", "Folder path");
    input.addEventListener("input", () => {
      state.path = input.value;
      if (state.review !== null) {
        state.review = null;
        state.confirmGit = false;
        render();
        joinPanel.querySelector<HTMLInputElement>("input.cloudless-input")?.focus();
      }
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") void reviewJoin();
    });
    field.append(input);
    const reviewButton = button("Review", () => void reviewJoin());
    reviewButton.disabled = state.busy;
    const pathRow = element("div", "add-row");
    pathRow.append(field, reviewButton);
    joinPanel.append(chooseRow, pathRow);
    if (state.error !== "") {
      const error = element("p", "add-error", state.error);
      error.setAttribute("role", "alert");
      joinPanel.append(error);
    }
    const review = state.review;
    if (review !== null) {
      const box = element("div", "preview");
      box.setAttribute("aria-label", "Review");
      box.append(
        element("code", "preview-folder", review.folder),
        element("p", "preview-name", `Revision ${review.number} of ${review.name}`),
        element(
          "p",
          "cloudless-help",
          `${review.folderExists ? "Written into this empty folder." : "Cloudless creates this folder."} ${plural(review.files.length, "file")} · ${plural(review.scripts, "script")} · ${formatSize(review.bytes)}`,
        ),
      );
      const table = element("table", "file-table");
      const body = element("tbody");
      for (const file of review.files) {
        const row = element("tr");
        row.dataset.path = file.path;
        const tags = element("td", "tags");
        if (file.script) tags.append(element("span", "tag tag--script", "script"));
        if (file.secrets.length > 0) {
          const secret = element("span", "tag tag--secret", "possible secret");
          secret.title = file.secrets.map((finding) => `Line ${finding.line}: ${finding.label}`).join("\n");
          tags.append(secret);
        }
        row.append(element("td", "path", file.path), element("td", "size", formatSize(file.size)), tags);
        body.append(row);
      }
      table.append(body);
      box.append(table);
      if (review.files.some((file) => !file.checked)) {
        box.append(element(
          "p",
          "foot",
          "Files not downloaded yet were not checked for possible secrets. Scripts are marked by name and by the executable flag.",
        ));
      }
      if (review.scripts > 0) {
        box.append(element(
          "p",
          "foot foot--warn",
          `This revision has ${plural(review.scripts, "script")}. Agents that use the skill set may run them. Join only if you trust the publisher.`,
        ));
      }
      if (review.gitRoot !== null) {
        const warning = element("label", "git-warning");
        const confirm = element("input", "skillsets-check");
        confirm.type = "checkbox";
        confirm.checked = state.confirmGit;
        confirm.addEventListener("change", () => {
          state.confirmGit = confirm.checked;
          render();
        });
        warning.append(confirm, ` This folder is inside the git working tree ${review.gitRoot}. Join into it anyway.`);
        box.append(warning);
      }
      joinPanel.append(box);
    }
    const actions = element("div", "add-row");
    const join = button("Join and download", () => void startJoin(), review === null ? SECONDARY : PRIMARY);
    join.disabled = state.busy || review === null || (review.gitRoot !== null && !state.confirmGit);
    actions.append(button("Cancel", () => closeJoin()), join);
    joinPanel.append(actions);
  };

  /** The history split: the latest revision, the other tips, and how to resolve it. */
  const renderSplitMessage = (
    selected: SkillSetDetail,
    stateMessage: (key: string, text: string, tone: "info" | "warning", actions?: readonly HTMLElement[]) => void,
  ): void => {
    const split = sharing?.split ?? null;
    const latest = sharing?.latest ?? null;
    if (sharing === null || split === null || latest === null || sharing.state !== "shared") return;
    const actions: HTMLElement[] = [button(split.otherCount === 1 ? "Compare the two" : "Compare them", () => {
      tab = "revisions";
      render();
    })];
    const publish = sharing.onLatest ? sharingAction(selected) : null;
    if (publish !== null) {
      publish.textContent = "Publish on top";
      actions.push(publish);
    }
    stateMessage(
      `split:${latest.revisionId}:${split.others.map((other) => other.revisionId).join(",")}`,
      splitText(split, latest),
      "warning",
      actions,
    );
  };

  const renderSharingMessages = (
    selected: SkillSetDetail,
    stateMessage: (key: string, text: string, tone: "info" | "warning", actions?: readonly HTMLElement[]) => void,
  ): void => {
    if (sharing === null || detail?.id !== selected.id) return;
    const publication = sharing.publication;
    if (publication !== null) {
      const cancellable = publication.state === "captured" || publication.state === "ready";
      const actions = cancellable
        ? [button(publication.kind === "share" ? "Stop sharing" : "Cancel publishing", () => void cancelPublication(selected.id))]
        : [];
      if (publication.waitingForCreator) {
        stateMessage(
          `creator:${publication.operationId}`,
          `Before anyone can share skill sets, the person who created this Workspace needs to install the ${context.package.displayName} Package once, so it can create the Workspace's key for skill set content. They don't need to be online afterwards. ${selected.name} stays private and keeps working for your agents. Cloudless shares it as soon as the key exists.`,
          "warning",
          actions,
        );
        return;
      }
      const doing = publication.kind === "share"
        ? `Sharing ${selected.name} with the Workspace…`
        : `Publishing revision ${(sharing.latest?.number ?? 0) + 1} of ${selected.name}…`;
      const why = publication.errorCode === null
        ? ""
        : publication.errorCode === "outcome_unknown"
          ? " Cloudless can't tell yet whether it was sent. It checks again when the Workspace history arrives, and never sends it twice."
          : ` It hasn't been sent yet (${publication.errorCode}); Cloudless keeps trying.`;
      stateMessage(`publication:${publication.operationId}:${publication.errorCode ?? ""}`, `${doing}${why}`, "info", actions);
      return;
    }
    const join = sharing.join;
    if (join !== null) {
      stateMessage(
        `join:${join.progress}:${join.present}`,
        joinProgressText(join.progress, join.present, join.total, join.folder),
        join.progress === "failed" ? "warning" : "info",
        [button("Stop joining", () => void cancelJoin(selected.id))],
      );
      return;
    }
    renderSplitMessage(selected, stateMessage);
    const incoming = sharing.incoming;
    const folder = selected.folder ?? "";
    if (incoming !== null) {
      const revision = incoming.revision;
      const from = `Revision ${revision.number} from ${revision.publisher}`;
      const key = `${incoming.state}:${revision.revisionId}`;
      const showEdits = button("Show my edits", () => {
        tab = "files";
        onlyEdits = true;
        render();
      });
      const overwriteButton = button("Apply and overwrite my edits", () => void openIncoming(selected.id, "overwrite"), DANGER);
      switch (incoming.state) {
        case "held": {
          const overlap = incoming.overlapping.length === 0
            ? ""
            : ` It also changes ${incoming.overlapping.join(", ")}, which you edited.`;
          stateMessage(
            key,
            `${from} is waiting. It was sent ${formatTime(revision.sentAt)} and isn't applied, because your copy has ${plural(sharing.edits, "unpublished edit")}.${overlap} To publish your edits, you need revision ${revision.number} first.`,
            "warning",
            [
              showEdits,
              button("Keep holding", () => {
                closed.add(`${selected.id}:${key}`);
                render();
              }),
              overwriteButton,
            ],
          );
          return;
        }
        case "needs_ack":
          stateMessage(
            key,
            `${from} changes scripts. It was sent ${formatTime(revision.sentAt)}. Review it before it's applied to ${folder}.`,
            "warning",
            [button("Review script changes", () => void openIncoming(selected.id, "review"), PRIMARY)],
          );
          return;
        case "applying":
          stateMessage(
            `${key}:${incoming.progress ?? ""}:${incoming.present}`,
            incoming.progress === "fetching" && incoming.total > 0
              ? `Applying revision ${revision.number} from ${revision.publisher}: downloading files, ${incoming.present} of ${incoming.total}.`
              : `Applying revision ${revision.number} from ${revision.publisher} to ${folder}…`,
            "info",
          );
          return;
        case "failed": {
          const where = incoming.errorPath === null ? "A file" : incoming.errorPath;
          const tryAgain = button("Try again", () => void dismissApply(selected.id), PRIMARY);
          if (incoming.errorCode === "path_exists") {
            // A file of the person's own: no overwrite is offered for it.
            stateMessage(
              `${key}:path_exists:${incoming.errorPath ?? ""}`,
              `${from} wasn't applied. ${pathExistsText(where, revision.number)}`,
              "warning",
              [tryAgain],
            );
            return;
          }
          stateMessage(
            `${key}:${incoming.errorPath ?? ""}`,
            `${from} wasn't applied. ${where} changed in ${folder} while Cloudless was applying it, so Cloudless left it as it is: it never overwrites a change it hasn't seen.`,
            "warning",
            [showEdits, overwriteButton, tryAgain],
          );
          return;
        }
      }
    }
    if (sharing.state === "shared" && !sharing.onLatest && sharing.latest !== null) {
      const base = sharing.baseNumber === null ? "" : ` Your copy is based on revision ${sharing.baseNumber}.`;
      stateMessage(
        `behind:${sharing.latest.revisionId}`,
        `Revision ${sharing.latest.number} by ${sharing.latest.publisher} is newer than your copy.${base} You can't publish until your copy is based on the latest revision.`,
        "info",
      );
      return;
    }
    if (sharing.state === "shared" && sharing.onLatest && sharing.edits > 0 && sharing.baseNumber !== null) {
      const actions: HTMLElement[] = [button("Show changes", () => {
        tab = "files";
        onlyEdits = true;
        render();
      })];
      const publish = sharingAction(selected);
      if (publish !== null) {
        publish.textContent = `Publish revision ${sharing.baseNumber + 1}`;
        actions.push(publish);
      }
      stateMessage(
        `drift:${sharing.baseRevisionId ?? ""}:${sharing.edits}`,
        `Your copy differs from revision ${sharing.baseNumber}. ${plural(sharing.edits, "file")} edited, added or removed in ${folder}. Teammates won't get these until you publish.`,
        "info",
        actions,
      );
    }
  };

  const renderStateMessages = (selected: SkillSetDetail | null): void => {
    stateMessages.replaceChildren();
    if (selected === null || adding !== null) return;
    const stateMessage = (key: string, text: string, tone: "info" | "warning", actions: readonly HTMLElement[] = []) => {
      const id = `${selected.id}:${key}`;
      if (closed.has(id)) return;
      stateMessages.append(message(text, tone, (node) => {
        closed.add(id);
        node.remove();
      }, actions));
    };
    renderSharingMessages(selected, stateMessage);
    if (sharingState(selected) === "available" || sharing?.join != null) return;
    if (selected.folder === null) {
      stateMessage(`unmapped:${selected.lastFolder ?? ""}`, unmappedText(selected.lastFolder), "info", [
        button("Map a folder", () => openAdd(selected.id, selected.lastFolder ?? "")),
      ]);
    } else if (selected.problem !== null) {
      const details = selected.problem === "manifest_invalid"
        ? selected.manifestProblems.map((problem) => MANIFEST_PROBLEM_TEXT[problem]).join(" ")
        : "";
      stateMessage(
        `${selected.problem}:${selected.manifestProblems.join(",")}`,
        `${folderProblemText(selected.problem, selected.folder)} ${details}`.trim(),
        "warning",
      );
    }
    if (selected.folder !== null && selected.outsideSkills > 0) {
      stateMessage(`outside:${selected.outsideSkills}`, outsideSkillsText(selected.outsideSkills), "warning");
    }
    if (selected.folder !== null && selected.misnamedSkills > 0) {
      stateMessage(`misnamed:${selected.misnamedSkills}`, misnamedSkillsText(selected.misnamedSkills), "warning");
    }
  };

  const renderMain = (): void => {
    const selected = detail !== null && detail.id === selectedId ? detail : null;
    const summary = skillSets.find((skillSet) => skillSet.id === selectedId) ?? null;
    addPanel.hidden = adding === null;
    const remote = summary !== null && adding === null && (summary.sharing === "available" || summary.joining);
    if (joining !== null && (summary === null || joining.skillSetId !== summary.id || !remote || summary.joining)) joining = null;
    joinPanel.hidden = joining === null;
    if (joining !== null && summary !== null) renderJoin(joining, summary.name);
    if (dialog !== null && (selected === null || adding !== null || sharing?.publication != null)) dialog = null;
    renderDialog(adding === null ? selected : null);
    headerActions.replaceChildren();
    if (adding !== null) {
      title.textContent = adding.skillSetId === null ? "Add a skill set" : (summary?.name ?? "Map a folder");
      status.textContent = adding.skillSetId === null ? "" : "Private · only you · not mapped to a folder";
      renderAdd(adding);
    } else if (summary === null) {
      title.textContent = context.package.displayName;
      status.textContent = !loaded ? "Loading…" : skillSets.length === 0 ? "No skill sets yet" : "Select a skill set.";
    } else {
      title.textContent = summary.name;
      const latest = selected !== null && sharing !== null ? sharing.latest : null;
      if (summary.joining) {
        status.textContent = `Joining · ${latest === null ? "" : `${revisionByline(latest)} · `}${sharing?.join?.folder ?? ""}`;
      } else if (summary.sharing === "available") {
        status.textContent = `Available · ${latest === null ? `revision ${summary.revision ?? ""}` : revisionByline(latest)} · not on this computer`;
        if (joining === null && selected !== null) {
          headerActions.append(button("Join…", () => {
            joining = { skillSetId: summary.id, path: "", review: null, confirmGit: false, busy: false, error: "" };
            render();
            joinPanel.querySelector<HTMLInputElement>("input.cloudless-input")?.focus();
          }, PRIMARY));
        }
      } else if (summary.sharing === "shared") {
        const at = latest === null ? (summary.revision === null ? "" : ` · revision ${summary.revision}`) : ` · ${revisionByline(latest)}`;
        status.textContent = `Shared with the Workspace${at} · ${summary.folder ?? "not mapped to a folder"}`;
      } else {
        status.textContent = `Private · only you · ${summary.folder ?? "not mapped to a folder"}`;
      }
      if (selected !== null && !remote) {
        // The main action, unless an incoming revision's message holds the next step.
        const action = sharingAction(selected, sharing?.incoming == null ? PRIMARY : SECONDARY);
        if (action !== null) headerActions.append(action);
      }
    }
    const showTabs = summary !== null && adding === null && !remote;
    tabs.hidden = !showTabs;
    tabPanel.hidden = !showTabs;
    empty.hidden = !(loaded && skillSets.length === 0 && adding === null);
    for (const [id, tabButton] of tabButtons) {
      const current = id === tab;
      tabButton.classList.toggle("is-current", current);
      tabButton.setAttribute("aria-selected", String(current));
      tabButton.tabIndex = current ? 0 : -1;
    }
    const skillsButton = tabButtons.get("skills");
    if (skillsButton !== undefined) {
      skillsButton.textContent = selected?.folder == null ? PAGE_TEXT.skillsTab : `${PAGE_TEXT.skillsTab} (${selected.skills.length})`;
    }
    const filesButton = tabButtons.get("files");
    if (filesButton !== undefined) {
      filesButton.textContent = files === null || selected?.folder == null ? "Files" : `Files (${files.files.length})`;
    }
    tabPanel.setAttribute("aria-labelledby", `tab-${tab}`);
    renderStateMessages(selected);

    if (!showTabs) return;
    if (selected === null) {
      tabPanel.replaceChildren(element("p", "cloudless-help", "Loading…"));
      return;
    }
    const content = tab === "readme"
      ? renderReadme(selected)
      : tab === "skills"
        ? renderSkills(selected)
        : tab === "files"
          ? renderFiles(selected)
          : tab === "revisions"
            ? renderRevisions(selected)
            : renderSettings(selected);
    tabPanel.replaceChildren(...content);
  };

  const render = (): void => {
    if (unmounted) return;
    renderList();
    renderMain();
  };

  // ----- requests -----
  const pending = new AbortController();

  /** Loads the selected skill set. `skillset.get` rescans its folder first (D4). */
  async function loadDetail(): Promise<void> {
    const id = selectedId;
    const mine = ++generation;
    if (id === null) {
      detail = null;
      files = null;
      sharing = null;
      revisions = null;
      render();
      return;
    }
    try {
      const got = await client.request("skillset.get", { skillSetId: id }, { signal: pending.signal });
      if (unmounted || mine !== generation) return;
      const listed = got.skillSet.folder === null
        ? null
        : await client.request("skillset.files", { skillSetId: id }, { signal: pending.signal });
      const history = got.sharing.state === "private"
        ? null
        : await client.request("skillset.revisions", { skillSetId: id }, { signal: pending.signal });
      if (unmounted || mine !== generation) return;
      detail = got.skillSet;
      files = listed;
      sharing = got.sharing;
      revisions = history;
      render();
    } catch (error) {
      if (mine === generation) fail(error);
    }
  }

  async function refresh(): Promise<void> {
    try {
      const response = await client.request("skillsets.list", {}, { signal: pending.signal });
      if (unmounted) return;
      skillSets = response.skillSets;
      loaded = true;
      if (selectedId !== null && !skillSets.some((skillSet) => skillSet.id === selectedId)) selectedId = null;
      if (selectedId === null) selectedId = skillSets[0]?.id ?? null;
      render();
      await loadDetail();
    } catch (error) {
      fail(error);
    }
  }

  function select(id: string): void {
    if (selectedId !== id) {
      detail = null;
      files = null;
      sharing = null;
      revisions = null;
      dialog = null;
      joining = null;
      onlyEdits = false;
      confirmingUnmap = false;
    }
    selectedId = id;
    adding = null;
    render();
    void loadDetail();
  }

  function openAdd(skillSetId: string | null, path: string): void {
    joining = null;
    dialog = null;
    adding = { skillSetId, path, preview: null, confirmGit: false, name: "", description: "", busy: false, error: "" };
    confirmingUnmap = false;
    render();
    addPanel.querySelector<HTMLInputElement>("input.cloudless-input")?.focus();
  }

  function closeAdd(): void {
    adding = null;
    void picker?.close();
    picker = null;
    render();
  }

  async function preview(): Promise<void> {
    const state = adding;
    if (state === null) return;
    const path = state.path.trim();
    if (path === "") {
      state.error = "Choose a folder, or type its absolute path.";
      render();
      return;
    }
    state.busy = true;
    state.error = "";
    state.preview = null;
    render();
    try {
      const answer = await client.request("skillset.preview", { path }, { signal: pending.signal });
      if (adding !== state) return;
      state.preview = answer.preview;
      state.path = answer.preview.folder;
      state.name = answer.preview.newManifest?.suggestedName ?? "";
      state.description = "";
    } catch (error) {
      if (unmounted || isAbortError(error) || adding !== state) return;
      state.error = refusalText(error, describePackageError(error));
    }
    state.busy = false;
    render();
  }

  async function createSkillSet(): Promise<void> {
    const state = adding;
    const found = state?.preview ?? null;
    if (state === null || found === null) return;
    state.busy = true;
    state.error = "";
    render();
    try {
      const description = state.description.trim();
      const payload = state.skillSetId !== null
        ? { path: found.folder, confirmGit: state.confirmGit, skillSetId: state.skillSetId }
        : found.newManifest !== null
          ? { path: found.folder, confirmGit: state.confirmGit, name: state.name, ...(description === "" ? {} : { description }) }
          : { path: found.folder, confirmGit: state.confirmGit };
      const created = await client.request("skillset.create", payload, { signal: pending.signal });
      if (adding !== state) return;
      adding = null;
      selectedId = created.skillSetId;
      tab = "readme";
      detail = null;
      files = null;
      await refresh();
    } catch (error) {
      if (unmounted || isAbortError(error) || adding !== state) return;
      state.busy = false;
      state.error = refusalText(error, describePackageError(error));
      // A file appeared since the preview: what it showed no longer holds.
      if (isPackageRequestError(error) && error.packageError?.code === "skillsets.file_exists") state.preview = null;
      render();
    }
  }

  /** Opens the native folder chooser; a selection is previewed (or reviewed) at once. */
  async function choose(): Promise<void> {
    const state = adding ?? joining;
    if (state === null) return;
    const current = () => adding === state || joining === state;
    const selected = () => (state === joining ? reviewJoin() : preview());
    await picker?.close();
    picker = null;
    try {
      const opened = await client.subscribe(
        "picker.choose",
        {},
        (event) => {
          if (current() && event.outcome === "selected") {
            state.path = event.path;
            void selected();
          }
        },
        {
          onTerminated: (error) => {
            if (error !== null && current()) {
              state.error = refusalText(error, describePackageError(error));
              render();
            }
          },
        },
      );
      if (unmounted || !current()) void opened.close();
      else picker = opened;
    } catch (error) {
      if (unmounted || isAbortError(error) || !current()) return;
      state.error = refusalText(error, describePackageError(error));
      render();
    }
  }

  async function share(id: string): Promise<void> {
    if (dialog?.kind !== "share") return;
    const open = dialog;
    open.busy = true;
    render();
    try {
      await client.request("skillset.share", { skillSetId: id }, { signal: pending.signal });
      if (dialog === open) dialog = null;
      await refresh();
    } catch (error) {
      if (dialog === open) dialog = null;
      render();
      fail(error);
    }
  }

  async function publishRevision(id: string): Promise<void> {
    if (dialog?.kind !== "publish") return;
    const open = dialog;
    open.busy = true;
    render();
    try {
      await client.request("skillset.publish", { skillSetId: id, summary: open.summary.trim() }, { signal: pending.signal });
      if (dialog === open) dialog = null;
      await refresh();
    } catch (error) {
      open.busy = false;
      render();
      fail(error);
    }
  }

  /** Opens the review or overwrite dialog and loads what it lists. */
  async function openIncoming(id: string, kind: "review" | "overwrite"): Promise<void> {
    const open: Extract<Dialog, { kind: "review" | "overwrite" }> = { kind, review: null, busy: false };
    dialog = open;
    render();
    try {
      const answer = await client.request("skillset.review", { skillSetId: id }, { signal: pending.signal });
      if (dialog !== open) return;
      open.review = answer.review;
      render();
    } catch (error) {
      if (dialog === open) dialog = null;
      render();
      fail(error);
    }
  }

  async function acknowledge(id: string, revisionId: string): Promise<void> {
    if (dialog?.kind !== "review") return;
    const open = dialog;
    open.busy = true;
    render();
    try {
      await client.request("skillset.acknowledge", { skillSetId: id, revisionId }, { signal: pending.signal });
      if (dialog === open) dialog = null;
      await refresh();
    } catch (error) {
      if (dialog === open) dialog = null;
      render();
      fail(error);
    }
  }

  async function overwrite(id: string, review: IncomingReview): Promise<void> {
    if (dialog?.kind !== "overwrite") return;
    const open = dialog;
    open.busy = true;
    render();
    try {
      await client.request(
        "skillset.apply.overwrite",
        {
          skillSetId: id,
          revisionId: review.revisionId,
          editsToken: review.editsToken,
          acknowledgeScripts: review.changes.some((change) => change.script),
        },
        { signal: pending.signal },
      );
      if (dialog === open) dialog = null;
      onlyEdits = false;
      await refresh();
    } catch (error) {
      if (dialog === open) dialog = null;
      render();
      fail(error);
    }
  }

  async function dismissApply(id: string): Promise<void> {
    try {
      await client.request("skillset.apply.dismiss", { skillSetId: id }, { signal: pending.signal });
      await refresh();
    } catch (error) {
      fail(error);
    }
  }

  async function cancelPublication(id: string): Promise<void> {
    try {
      await client.request("skillset.publication.cancel", { skillSetId: id }, { signal: pending.signal });
      await refresh();
    } catch (error) {
      fail(error);
    }
  }

  async function reviewJoin(): Promise<void> {
    const state = joining;
    if (state === null) return;
    const path = state.path.trim();
    if (path === "") {
      state.error = "Choose a folder, or type its absolute path.";
      render();
      return;
    }
    state.busy = true;
    state.error = "";
    state.review = null;
    render();
    try {
      const answer = await client.request(
        "skillset.join.preview",
        { skillSetId: state.skillSetId, path },
        { signal: pending.signal },
      );
      if (joining !== state) return;
      state.review = answer.review;
      state.path = answer.review.folder;
    } catch (error) {
      if (unmounted || isAbortError(error) || joining !== state) return;
      state.error = refusalText(error, describePackageError(error));
    }
    state.busy = false;
    render();
  }

  async function startJoin(): Promise<void> {
    const state = joining;
    const review = state?.review ?? null;
    if (state === null || review === null) return;
    state.busy = true;
    state.error = "";
    render();
    try {
      await client.request(
        "skillset.join",
        { skillSetId: state.skillSetId, path: review.folder, revisionId: review.revisionId, confirmGit: state.confirmGit },
        { signal: pending.signal },
      );
      if (joining === state) joining = null;
      await refresh();
    } catch (error) {
      if (unmounted || isAbortError(error) || joining !== state) return;
      state.busy = false;
      state.review = null;
      state.error = refusalText(error, describePackageError(error));
      render();
    }
  }

  function closeJoin(): void {
    joining = null;
    void picker?.close();
    picker = null;
    render();
  }

  async function cancelJoin(id: string): Promise<void> {
    try {
      await client.request("skillset.join.cancel", { skillSetId: id }, { signal: pending.signal });
      await refresh();
    } catch (error) {
      fail(error);
    }
  }

  async function unmap(id: string): Promise<void> {
    try {
      const answer = await client.request("skillset.unmap", { skillSetId: id }, { signal: pending.signal });
      if (unmounted) return;
      confirmingUnmap = false;
      closed.delete(`${id}:unmapped:${answer.folder}`);
      await refresh();
    } catch (error) {
      fail(error);
    }
  }

  // ----- layout -----
  const remembered = createRememberedState<UiState>({
    load: async () => (await client.request("skillsets.ui_state.get", {})).state,
    save: (state) => client.request("skillsets.ui_state.put", { state }),
    maxBytes: UI_STATE_MAX_BYTES,
  });
  // A layout the person changed before the remembered one arrived wins over it.
  let layoutChanged = false;
  const layout = createPanelLayout({
    root: context.root,
    left: [{
      id: "skill-sets",
      title: "Skill sets",
      content: list,
      defaultWidth: 248,
      minWidth: 180,
      maxWidth: 420,
      actions: [addButton],
    }],
    main,
    onChange: (state) => {
      layoutChanged = true;
      remembered.update({ layout: state });
    },
  });

  let subscription: PackageSubscription | null = null;

  // Opening the page rescans (through `refresh`), and so does regaining focus (D4).
  const onFocus = (): void => {
    if (!unmounted && document.visibilityState !== "hidden" && adding === null && joining === null) void loadDetail();
  };
  window.addEventListener("focus", onFocus);
  document.addEventListener("visibilitychange", onFocus);

  render();

  void remembered.load().then((state) => {
    if (!unmounted && !layoutChanged && state?.layout !== undefined) layout.restore(state.layout);
  });

  void client
    .subscribe("skillsets.changed", {}, () => refresh())
    .then((opened) => {
      if (unmounted) void opened.close();
      else subscription = opened;
    })
    .catch(fail);

  void refresh();

  return async () => {
    if (unmounted) return;
    unmounted = true;
    pending.abort();
    window.removeEventListener("focus", onFocus);
    document.removeEventListener("visibilitychange", onFocus);
    const closing = [subscription?.close(), picker?.close()];
    subscription = null;
    picker = null;
    // Send a pending layout change before the mount goes away, so a Package switch keeps it.
    const saved = remembered.close();
    layout.dispose();
    cleanupStyles();
    cleanupKit();
    await Promise.all([saved, ...closing]);
  };
}
