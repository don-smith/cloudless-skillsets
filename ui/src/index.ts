import {
  adoptPackageStyles,
  createPanelLayout,
  createRememberedState,
  describePackageError,
  installPackageUiKit,
  isAbortError,
  typedPackageClient,
  type PackageMountContext,
  type PackageSubscription,
  type PackageUnmount,
} from "@cloudless/package-ui-sdk";

import type {
  PackageContract,
  Preview,
  SkillSetDetail,
  SkillSetSummary,
  UiState,
} from "./contract.generated";
import { renderMarkdown } from "./markdown";
import { PACKAGE_STYLES } from "./styles";
import { MANIFEST_PROBLEM_TEXT, folderProblemText, formatSize, plural, refusalText } from "./text";

type Requests = PackageContract["requests"];
type FilesResponse = Requests["skillset.files"]["response"];

/** The largest remembered UI state this UI sends, in compact JSON bytes. */
export const UI_STATE_MAX_BYTES = 16_384;

/** The tabs of a selected skill set, in order. */
export const TABS = Object.freeze([
  { id: "readme", label: "README" },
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

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className !== "") node.className = className;
  if (text !== "") node.textContent = text;
  return node;
}

function button(label: string, onClick: () => void, className = "cloudless-control cloudless-control--secondary"): HTMLButtonElement {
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
  busy: boolean;
  error: string;
};

const SKILL_PROBLEM_TEXT = {
  front_matter_missing: "SKILL.md has no front matter.",
  name_missing: "SKILL.md front matter has no name.",
  description_missing: "SKILL.md front matter has no description.",
  unreadable: "SKILL.md cannot be read.",
} as const;

const unmappedText = (lastFolder: string | null): string =>
  lastFolder === null ? "Not mapped to a folder." : `Not mapped to a folder. The files are still in ${lastFolder}.`;

/**
 * Mounts the Skill Sets page, layout A: the skill sets in a left panel, and the selected one in
 * the main view with its header, a message area and the README, Files, Revisions and Settings
 * tabs. The + in the panel header adds a skill set from a folder.
 *
 * It returns its unmount synchronously, before the first request answers, so the Shell can take
 * the mount down while a request is still in flight. The panel layout is remembered in the
 * Backend's memory through `skillsets.ui_state.*`, so it survives a Package switch.
 */
export function mount(context: PackageMountContext): PackageUnmount {
  const client = typedPackageClient<PackageContract>(context.client);
  const cleanupKit = installPackageUiKit(context.root);
  const cleanupStyles = adoptPackageStyles(context.root, PACKAGE_STYLES);

  let skillSets: readonly SkillSetSummary[] = [];
  let loaded = false;
  let selectedId: string | null = null;
  let detail: SkillSetDetail | null = null;
  let files: FilesResponse | null = null;
  let tab: TabId = "readme";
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
  header.append(title, status);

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
    button("Add a skill set", () => openAdd(null, "")),
  );

  main.append(header, messages, addPanel, tabs, tabPanel, empty);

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
    if (skillSet.folder === null) badge("No folder", "badge--muted");
    else if (skillSet.problem === "folder_missing") badge("Folder missing", "badge--warn");
    else if (skillSet.problem !== null) badge("Needs attention", "badge--warn");
    else badge("Private", "badge--muted");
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
        element("span", "list-meta", skillSet.agentEnabled ? "Private · Agent" : "Private"),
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
    if (selected.skills.length > 0) {
      const section = element("section", "skills");
      section.append(element("h2", "", `Skills (${selected.skills.length})`));
      const items = element("ul", "skill-list");
      for (const skill of selected.skills) {
        const item = element("li");
        item.append(element("span", "skill-name", skill.name), " ", element("code", "skill-path", skill.path));
        if (skill.description !== null) item.append(element("p", "skill-description", skill.description));
        if (skill.problem !== null) item.append(element("p", "skill-problem", SKILL_PROBLEM_TEXT[skill.problem]));
        items.append(item);
      }
      section.append(items);
      parts.push(section);
    }
    return parts;
  };

  // ----- Files -----
  const renderFiles = (selected: SkillSetDetail): HTMLElement[] => {
    if (selected.folder === null) {
      return [element("p", "cloudless-help", "Not mapped to a folder, so there are no files to show.")];
    }
    if (files === null) return [element("p", "cloudless-help", "Loading files…")];
    const table = element("table", "file-table");
    const head = element("thead");
    const headRow = element("tr");
    headRow.append(element("th", "", "Path"), element("th", "", ""), element("th", "size", "Size"));
    head.append(headRow);
    const body = element("tbody");
    for (const file of files.files) {
      const row = element("tr");
      row.dataset.path = file.path;
      const tags = element("td", "tags");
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
    if (files.files.length === 0) {
      const row = element("tr");
      const cell = element("td", "cloudless-help", "No files.");
      cell.colSpan = 3;
      row.append(cell);
      body.append(row);
    }
    table.append(head, body);
    const parts: HTMLElement[] = [table];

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
    const checkbox = element("input");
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
    const sharing = element("div", "setting-row");
    const sharingText = element("div");
    sharingText.append(
      element("strong", "", "Sharing"),
      element("span", "cloudless-help setting-help", "Private to you. Only agents on this computer can use it."),
    );
    sharing.append(sharingText);
    parts.push(sharing);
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
        "Choose a folder on this computer. It may already hold content. It needs a skillset.json with a name, and a README.md, at the top. The skill set stays private to you.",
      ),
    );
    const chooseRow = element("div", "add-row");
    const chooseButton = button("Choose folder…", () => void choose());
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
      if (found.problems.length > 0) {
        const problems = element("ul", "preview-problems");
        for (const problem of found.problems) problems.append(element("li", "", MANIFEST_PROBLEM_TEXT[problem]));
        summary.append(element("p", "preview-refusal", "This folder is not a skill set yet:"), problems);
      }
      if (found.gitRoot !== null) {
        const warning = element("label", "git-warning");
        const confirm = element("input");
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
    const create = button(state.skillSetId === null ? "Add skill set" : "Map folder", () => void createSkillSet());
    create.disabled = state.busy || found === null || !found.ready || (found.gitRoot !== null && !state.confirmGit);
    actions.append(button("Cancel", () => closeAdd()), create);
    addPanel.append(actions);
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
  };

  const renderMain = (): void => {
    const selected = detail !== null && detail.id === selectedId ? detail : null;
    const summary = skillSets.find((skillSet) => skillSet.id === selectedId) ?? null;
    addPanel.hidden = adding === null;
    if (adding !== null) {
      title.textContent = adding.skillSetId === null ? "Add a skill set" : (summary?.name ?? "Map a folder");
      status.textContent = adding.skillSetId === null ? "" : "Private · only you · not mapped to a folder";
      renderAdd(adding);
    } else if (summary === null) {
      title.textContent = context.package.displayName;
      status.textContent = !loaded ? "Loading…" : skillSets.length === 0 ? "No skill sets yet" : "Select a skill set.";
    } else {
      title.textContent = summary.name;
      status.textContent = `Private · only you · ${summary.folder ?? "not mapped to a folder"}`;
    }
    const showTabs = summary !== null && adding === null;
    tabs.hidden = !showTabs;
    tabPanel.hidden = !showTabs;
    empty.hidden = !(loaded && skillSets.length === 0 && adding === null);
    for (const [id, tabButton] of tabButtons) {
      const current = id === tab;
      tabButton.classList.toggle("is-current", current);
      tabButton.setAttribute("aria-selected", String(current));
      tabButton.tabIndex = current ? 0 : -1;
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
      : tab === "files"
        ? renderFiles(selected)
        : tab === "revisions"
          ? [element("p", "cloudless-help", "Not shared yet, so there are no revisions. Your files are only on this computer.")]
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
      render();
      return;
    }
    try {
      const got = await client.request("skillset.get", { skillSetId: id }, { signal: pending.signal });
      if (unmounted || mine !== generation) return;
      const listed = got.skillSet.folder === null
        ? null
        : await client.request("skillset.files", { skillSetId: id }, { signal: pending.signal });
      if (unmounted || mine !== generation) return;
      detail = got.skillSet;
      files = listed;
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
      confirmingUnmap = false;
    }
    selectedId = id;
    adding = null;
    render();
    void loadDetail();
  }

  function openAdd(skillSetId: string | null, path: string): void {
    adding = { skillSetId, path, preview: null, confirmGit: false, busy: false, error: "" };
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
      const payload = state.skillSetId === null
        ? { path: found.folder, confirmGit: state.confirmGit }
        : { path: found.folder, confirmGit: state.confirmGit, skillSetId: state.skillSetId };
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
      render();
    }
  }

  /** Opens the native folder chooser; a selection is previewed at once. */
  async function choose(): Promise<void> {
    const state = adding;
    if (state === null) return;
    await picker?.close();
    picker = null;
    try {
      const opened = await client.subscribe(
        "picker.choose",
        {},
        (event) => {
          if (adding === state && event.outcome === "selected") {
            state.path = event.path;
            void preview();
          }
        },
        {
          onTerminated: (error) => {
            if (error !== null && adding === state) {
              state.error = refusalText(error, describePackageError(error));
              render();
            }
          },
        },
      );
      if (unmounted || adding !== state) void opened.close();
      else picker = opened;
    } catch (error) {
      if (unmounted || isAbortError(error) || adding !== state) return;
      state.error = refusalText(error, describePackageError(error));
      render();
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
    if (!unmounted && document.visibilityState !== "hidden" && adding === null) void loadDetail();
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
