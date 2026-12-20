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

import type { PackageContract, SkillSetSummary, UiState } from "./contract.generated";
import { PACKAGE_STYLES } from "./styles";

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

/** What each tab says until it has content of its own. */
const TAB_PLACEHOLDERS: Readonly<Record<TabId, string>> = {
  readme: "The skill set's README appears here.",
  files: "The skill set's files appear here, with scripts, local edits and possible secrets marked.",
  revisions: "Shared revisions appear here, with who published each one and when it was sent.",
  settings: "Settings for this skill set on this computer appear here.",
};

const svg = (tag: string, attributes: Record<string, string>): SVGElement => {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  return element;
};

/** A 16-pixel X, drawn with two strokes in the current text color. */
function closeIcon(): SVGElement {
  const icon = svg("svg", { viewBox: "0 0 16 16", width: "16", height: "16", "aria-hidden": "true", focusable: "false" });
  icon.append(
    svg("path", { d: "M4 4l8 8M12 4l-8 8", stroke: "currentColor", "stroke-width": "1.5", "stroke-linecap": "round" }),
  );
  return icon;
}

/**
 * Mounts the Skill Sets page, layout A: the skill sets in a left panel, and the selected one in
 * the main view with its header, a message area and the README, Files, Revisions and Settings
 * tabs.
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
  let tab: TabId = "readme";
  let unmounted = false;

  // ----- left panel: the list -----
  const list = document.createElement("div");
  list.className = "skill-set-list";
  list.setAttribute("role", "list");
  list.setAttribute("aria-label", "Skill sets");

  // ----- main view -----
  const main = document.createElement("section");
  main.className = "skill-set-main";
  const header = document.createElement("header");
  header.className = "skill-set-header";
  const title = document.createElement("h1");
  const status = document.createElement("p");
  status.className = "skill-set-status";
  header.append(title, status);

  const messages = document.createElement("div");
  messages.className = "messages";
  messages.setAttribute("aria-live", "polite");

  const tabs = document.createElement("div");
  tabs.className = "tabs";
  tabs.setAttribute("role", "tablist");
  tabs.setAttribute("aria-label", "Skill set");
  const tabButtons = new Map<TabId, HTMLButtonElement>();
  for (const { id, label } of TABS) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "tab";
    button.id = `tab-${id}`;
    button.dataset.tab = id;
    button.setAttribute("role", "tab");
    button.setAttribute("aria-controls", "tab-panel");
    button.textContent = label;
    button.addEventListener("click", () => {
      tab = id;
      render();
    });
    tabButtons.set(id, button);
    tabs.append(button);
  }
  const tabPanel = document.createElement("div");
  tabPanel.className = "tab-panel";
  tabPanel.id = "tab-panel";
  tabPanel.setAttribute("role", "tabpanel");

  const empty = document.createElement("div");
  empty.className = "empty-state";
  const emptyTitle = document.createElement("h2");
  emptyTitle.textContent = "No skill sets yet";
  const emptyText = document.createElement("p");
  emptyText.className = "cloudless-help";
  emptyText.textContent =
    "A skill set is a folder of agent skills, scripts and assets. Once you add one, it is listed here.";
  empty.append(emptyTitle, emptyText);

  main.append(header, messages, tabs, tabPanel, empty);

  /** Shows a message above the tabs. It stays until the person closes it with its X. */
  const showMessage = (text: string, tone: "error" | "info"): void => {
    const message = document.createElement("div");
    message.className = `message message--${tone}`;
    message.setAttribute("role", tone === "error" ? "alert" : "status");
    const body = document.createElement("p");
    body.className = "message-body";
    body.textContent = text;
    const close = document.createElement("button");
    close.type = "button";
    close.className = "message-close";
    close.setAttribute("aria-label", "Close message");
    close.title = "Close";
    close.append(closeIcon());
    close.addEventListener("click", () => message.remove());
    message.append(body, close);
    messages.append(message);
  };

  const renderList = (): void => {
    list.replaceChildren();
    if (loaded && skillSets.length === 0) {
      const none = document.createElement("p");
      none.className = "cloudless-help list-empty";
      none.textContent = "No skill sets yet.";
      list.append(none);
      return;
    }
    for (const skillSet of skillSets) {
      const row = document.createElement("button");
      row.type = "button";
      row.className = "list-row";
      row.dataset.id = skillSet.id;
      row.setAttribute("role", "listitem");
      if (skillSet.id === selectedId) {
        row.classList.add("is-current");
        row.setAttribute("aria-current", "true");
      }
      const name = document.createElement("span");
      name.className = "list-title";
      name.textContent = skillSet.name;
      const meta = document.createElement("span");
      meta.className = "list-meta";
      meta.textContent = skillSet.folder === null ? "Not on this computer" : "Private";
      row.append(name, meta);
      row.addEventListener("click", () => {
        selectedId = skillSet.id;
        render();
      });
      list.append(row);
    }
  };

  const renderMain = (): void => {
    const selected = skillSets.find((skillSet) => skillSet.id === selectedId) ?? null;
    if (selected === null) {
      title.textContent = context.package.displayName;
      status.textContent = !loaded ? "Loading…" : skillSets.length === 0 ? "No skill sets yet" : "Select a skill set.";
    } else {
      title.textContent = selected.name;
      status.textContent = selected.folder ?? "Not mapped to a folder on this computer";
    }
    const showTabs = selected !== null;
    tabs.hidden = !showTabs;
    tabPanel.hidden = !showTabs;
    empty.hidden = !(loaded && skillSets.length === 0);
    for (const [id, button] of tabButtons) {
      const current = id === tab;
      button.classList.toggle("is-current", current);
      button.setAttribute("aria-selected", String(current));
      button.tabIndex = current ? 0 : -1;
    }
    tabPanel.setAttribute("aria-labelledby", `tab-${tab}`);
    const placeholder = document.createElement("p");
    placeholder.className = "cloudless-help";
    placeholder.textContent = TAB_PLACEHOLDERS[tab];
    tabPanel.replaceChildren(placeholder);
  };

  const render = (): void => {
    if (unmounted) return;
    renderList();
    renderMain();
  };

  const remembered = createRememberedState<UiState>({
    load: async () => (await client.request("skillsets.ui_state.get", {})).state,
    save: (state) => client.request("skillsets.ui_state.put", { state }),
    maxBytes: UI_STATE_MAX_BYTES,
  });
  // A layout the person changed before the remembered one arrived wins over it.
  let layoutChanged = false;
  const layout = createPanelLayout({
    root: context.root,
    left: [{ id: "skill-sets", title: "Skill sets", content: list, defaultWidth: 248, minWidth: 180, maxWidth: 420 }],
    main,
    onChange: (state) => {
      layoutChanged = true;
      remembered.update({ layout: state });
    },
  });

  const pending = new AbortController();
  let subscription: PackageSubscription | null = null;

  const fail = (error: unknown): void => {
    if (unmounted || isAbortError(error)) return;
    showMessage(describePackageError(error), "error");
  };

  const refresh = async (): Promise<void> => {
    try {
      const response = await client.request("skillsets.list", {}, { signal: pending.signal });
      if (unmounted) return;
      skillSets = response.skillSets;
      loaded = true;
      if (selectedId !== null && !skillSets.some((skillSet) => skillSet.id === selectedId)) selectedId = null;
      if (selectedId === null) selectedId = skillSets[0]?.id ?? null;
      render();
    } catch (error) {
      fail(error);
    }
  };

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
    const closing = subscription?.close();
    subscription = null;
    // Send a pending layout change before the mount goes away, so a Package switch keeps it.
    const saved = remembered.close();
    layout.dispose();
    cleanupStyles();
    cleanupKit();
    await Promise.all([saved, closing]);
  };
}
