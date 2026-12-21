// @vitest-environment happy-dom
import {
  createFakePackageClient,
  createPackageRequestError,
  createTestMountContext,
} from "@cloudless/package-ui-sdk/testing";
import uiContract from "../../ui-contract.json";
import type { PackageValue } from "@cloudless/package-ui-sdk";
import { describe, expect, it } from "vitest";

import type { IncomingReview, PackageContract, Preview, Review, Revision, Sharing, SkillSetDetail, SkillSetSummary, UiState } from "./contract.generated";
import { mount } from "./index";
import { renderMarkdown, safeLink } from "./markdown";
import { PACKAGE_STYLES } from "./styles";
import { refusalText, splitText } from "./text";

const LIST = "skillsets.list";
const CHANGED = "skillsets.changed";
const UI_STATE_GET = "skillsets.ui_state.get";
const UI_STATE_PUT = "skillsets.ui_state.put";

type Requests = PackageContract["requests"];
type Handler = (payload: PackageValue, signal?: AbortSignal) => PackageValue | Promise<PackageValue>;
type FilesResponse = Requests["skillset.files"]["response"];

const MYFLOW: SkillSetSummary = {
  id: "0123456789abcdef0123456789abcdef",
  name: "MyFlow",
  folder: "/home/someone/myflow",
  agentEnabled: true,
  problem: null,
  sharing: "private",
  revision: null,
  joining: false,
  incoming: null,
  edited: false,
  split: false,
};
const DESIGN: SkillSetSummary = {
  id: "fedcba9876543210fedcba9876543210",
  name: "Design kit",
  folder: null,
  agentEnabled: false,
  problem: null,
  sharing: "private",
  revision: null,
  joining: false,
  incoming: null,
  edited: false,
  split: false,
};

const PRIVATE: Sharing = {
  state: "private",
  enabled: true,
  latest: null,
  baseRevisionId: null,
  baseNumber: null,
  onLatest: false,
  publication: null,
  join: null,
  incoming: null,
  edits: 0,
  split: null,
};
const R1 = "1".repeat(64);
const R2 = "2".repeat(64);
const LATEST = { revisionId: R2, number: 2, sentAt: Date.UTC(2026, 11, 20, 9, 30), publisher: "Ana" };
const SHARED: Sharing = { ...PRIVATE, state: "shared", latest: LATEST, baseRevisionId: R2, baseNumber: 2, onLatest: true };

function detailOf(summary: SkillSetSummary, overrides: Partial<SkillSetDetail> = {}): SkillSetDetail {
  return {
    id: summary.id,
    name: summary.name,
    description: null,
    folder: summary.folder,
    lastFolder: summary.folder ?? "/home/someone/design",
    agentEnabled: summary.agentEnabled,
    problem: summary.problem,
    manifestProblems: [],
    readme: summary.folder === null ? null : { markdown: "# MyFlow\n\nFive **stages**.", truncated: false },
    skills: [],
    outsideSkills: 0,
    misnamedSkills: 0,
    ...overrides,
  };
}

const FILES: FilesResponse = {
  files: [
    { path: "README.md", size: 120, executable: false, script: false, secrets: [] },
    { path: "install", size: 30, executable: true, script: true, secrets: [] },
    { path: "notes.md", size: 50, executable: false, script: false, secrets: [{ line: 3, label: "GitHub token" }] },
    { path: "skills/plan/scripts/cli.mjs", size: 2048, executable: false, script: true, secrets: [] },
  ],
  symlinks: ["linked"],
  unreadable: [],
  ignored: 2,
  defaultIgnores: [".git/", "node_modules/", ".DS_Store", "*.log", ".env", ".env.*"],
  manifestIgnores: ["*.tmp"],
  truncated: false,
  localEdits: [],
  incoming: [],
  incomingNumber: null,
};

const READY: Preview = {
  folder: "/home/someone/kit",
  name: "Kit",
  description: null,
  ready: true,
  problems: [],
  gitRoot: null,
  files: 3,
  scripts: 1,
  possibleSecrets: 0,
  bytes: 300,
  skills: 1,
  truncated: false,
  newManifest: null,
};

function fakeClient(overrides: {
  list?: Handler;
  remembered?: UiState | null;
  saved?: UiState[];
  requests?: Readonly<Record<string, Handler>>;
  picker?: (payload: PackageValue) => void | Promise<void>;
} = {}) {
  const defaults: Record<string, Handler> = {
    "skillset.get": (payload) => {
      const id = (payload as { skillSetId: string }).skillSetId;
      const summary = [MYFLOW, DESIGN].find((skillSet) => skillSet.id === id) ?? MYFLOW;
      return { skillSet: detailOf(summary), sharing: PRIVATE };
    },
    "skillset.files": () => FILES,
  };
  return createFakePackageClient({
    contract: uiContract,
    requests: {
      ...defaults,
      [LIST]: overrides.list ?? (() => ({ skillSets: [] })),
      [UI_STATE_GET]: () => ({ state: overrides.remembered ?? null }),
      [UI_STATE_PUT]: (payload: PackageValue) => {
        overrides.saved?.push((payload as Requests[typeof UI_STATE_PUT]["request"]).state);
        return {};
      },
      ...overrides.requests,
    },
    subscriptions: { [CHANGED]: () => undefined, "picker.choose": overrides.picker ?? (() => undefined) },
  });
}

function setup(client: ReturnType<typeof fakeClient>) {
  const root = document.createElement("div").attachShadow({ mode: "open" });
  const sheetsBefore = root.adoptedStyleSheets.length;
  const unmount = mount(createTestMountContext({ root, client: client.client, displayName: "Skill Sets" }));
  const panel = () => root.querySelector<HTMLElement>('.cloudless-panel-side[data-panel-id="skill-sets"]')!;
  const main = () => root.querySelector<HTMLElement>(".skill-set-main")!;
  const visible = (selector: string) => {
    const node = root.querySelector<HTMLElement>(selector);
    return node !== null && !node.hidden;
  };
  const buttonNamed = (name: string) =>
    [...root.querySelectorAll<HTMLButtonElement>("button")].find((node) => node.textContent === name);
  const openTab = (name: string) => [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    .find((node) => node.textContent?.startsWith(name))!
    .click();
  const panelText = () => root.querySelector('[role="tabpanel"]')?.textContent ?? "";
  return { root, unmount, panel, main, visible, sheetsBefore, buttonNamed, openTab, panelText };
}

async function settle(): Promise<void> {
  for (let index = 0; index < 20; index += 1) await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
  for (let index = 0; index < 20; index += 1) await Promise.resolve();
}

describe("Skill Sets page", () => {
  it("mounts layout A synchronously and shows the empty state when there are no skill sets", async () => {
    const client = fakeClient();
    const { root, unmount, panel, main, visible, sheetsBefore } = setup(client);

    expect(panel().querySelector("h2")?.textContent).toBe("Skill sets");
    expect(panel().querySelector('button[aria-label="Add skill set"]')).not.toBeNull();
    expect(main().classList.contains("cloudless-panels__main")).toBe(true);
    expect(main().querySelector("h1")?.textContent).toBe("Skill Sets");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("Loading…");
    // The SDK kit and this Package's own sheet.
    expect(root.adoptedStyleSheets).toHaveLength(sheetsBefore + 2);
    await settle();

    expect(client.calls.map(({ operation }) => operation).sort()).toEqual([CHANGED, LIST, UI_STATE_GET].sort());
    expect(visible(".empty-state")).toBe(true);
    expect(root.querySelector(".empty-state h2")?.textContent).toBe("No skill sets yet");
    expect(panel().textContent).toContain("No skill sets yet.");
    expect(visible(".tabs")).toBe(false);

    await unmount();
  });

  it("lists skill sets with badges, selects the first, and shows its status line and tabs", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW, DESIGN] }) });
    const { root, unmount, main, visible, panelText } = setup(client);
    await settle();

    const rows = [...root.querySelectorAll<HTMLButtonElement>(".list-row")];
    expect(rows.map((row) => row.querySelector(".list-title")?.textContent)).toEqual(["MyFlow", "Design kit"]);
    expect(rows.map((row) => row.querySelector(".badges")?.textContent)).toEqual(["Private", "No folder"]);
    expect(rows[0]!.querySelector(".list-meta")?.textContent).toBe("Private · Agent");
    expect(rows[0]!.getAttribute("aria-current")).toBe("true");
    expect(main().querySelector("h1")?.textContent).toBe("MyFlow");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("Private · only you · /home/someone/myflow");
    expect(visible(".empty-state")).toBe(false);

    const tabs = [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
    expect(tabs.map((tab) => tab.textContent)).toEqual(["README", "Skills (0)", "Files (4)", "Revisions", "Settings"]);
    expect(tabs[0]!.getAttribute("aria-selected")).toBe("true");
    expect(client.calls.filter(({ operation }) => operation === "skillset.get")).toEqual([
      { operation: "skillset.get", payload: { skillSetId: MYFLOW.id } },
    ]);

    tabs[3]!.click();
    expect(panelText()).toContain("Not shared yet");

    rows[1]!.click();
    await settle();
    expect(main().querySelector("h1")?.textContent).toBe("Design kit");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("Private · only you · not mapped to a folder");

    await unmount();
  });

  it("renders the README as Markdown with raw HTML escaped and unsafe links dropped", async () => {
    const markdown = [
      "# MyFlow",
      "",
      "<script>alert(1)</script> <b>bold</b>",
      "",
      "[safe](https://example.com) [relative](docs/guide.md) [bad](javascript:alert(1)) [data](data:text/html,x)",
      "",
      "![diagram](diagram.png)",
    ].join("\n");
    const client = fakeClient({
      list: () => ({ skillSets: [MYFLOW] }),
      requests: {
        "skillset.get": () => ({
          skillSet: detailOf(MYFLOW, {
            readme: { markdown, truncated: false },
            skills: [{ name: "plan", description: "Produce the plan.", path: "skills/plan", problem: null }],
          }),
          sharing: PRIVATE,
        }),
      },
    });
    const { root, unmount, panelText } = setup(client);
    await settle();

    const readme = root.querySelector<HTMLElement>(".readme")!;
    expect(readme.querySelector("h1")?.textContent).toBe("MyFlow");
    expect(readme.querySelector("script")).toBeNull();
    expect(readme.querySelector("b")).toBeNull();
    expect(readme.textContent).toContain("<script>alert(1)</script>");
    const links = [...readme.querySelectorAll("a")].map((link) => link.getAttribute("href"));
    expect(links).toEqual(["https://example.com", "docs/guide.md"]);
    expect(readme.querySelector("a")?.getAttribute("rel")).toBe("noopener noreferrer");
    expect(readme.querySelector("img")).toBeNull();
    expect(readme.querySelector(".md-image")?.textContent).toBe("diagram");
    // The README tab shows only the README; the skills have their own tab.
    expect(panelText()).not.toContain("Produce the plan.");
    expect(root.querySelector(".skill-list")).toBeNull();

    await unmount();
  });

  it("marks scripts and possible secrets in the Files tab, with counts and the default ignores", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW] }) });
    const { root, unmount, openTab } = setup(client);
    await settle();
    openTab("Files");

    const row = (path: string) => root.querySelector<HTMLElement>(`tr[data-path="${path}"]`)!;
    expect(row("install").querySelector(".tag--script")?.textContent).toBe("script");
    expect(row("skills/plan/scripts/cli.mjs").querySelector(".tag--script")).not.toBeNull();
    expect(row("README.md").querySelector(".tag")).toBeNull();
    const secret = row("notes.md").querySelector<HTMLElement>(".tag--secret")!;
    expect(secret.textContent).toBe("possible secret");
    expect(secret.title).toBe("Line 3: GitHub token");
    expect(row("skills/plan/scripts/cli.mjs").querySelector(".size")?.textContent).toBe("2.0 KB");

    const foot = root.querySelector(".foot")!.textContent ?? "";
    expect(foot).toContain("4 files · 2 scripts · 1 possible secret");
    expect(foot).toContain("ignored by default: .git/ node_modules/ .DS_Store *.log .env .env.*");
    expect(foot).toContain("also ignored by skillset.json: *.tmp");
    expect(root.querySelector('[role="tabpanel"]')?.textContent).toContain("Symbolic links, listed and not followed: linked");

    await unmount();
  });

  it("turns the Agent switch off through the Backend", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW] }), requests: { "skillset.agent.set": () => ({}) } });
    const { root, unmount, openTab, panelText } = setup(client);
    await settle();
    openTab("Settings");
    expect(panelText()).toContain("In-app Agent can use this skill set");
    expect(panelText()).toContain("External agents read the folder directly.");

    const checkbox = root.querySelector<HTMLInputElement>('.switch-row input[type="checkbox"]')!;
    expect(checkbox.checked).toBe(true);
    checkbox.checked = false;
    checkbox.dispatchEvent(new Event("change"));
    await settle();

    expect(client.calls.find(({ operation }) => operation === "skillset.agent.set")?.payload).toEqual({
      skillSetId: MYFLOW.id,
      enabled: false,
    });
    await unmount();
  });

  it("says in Settings that unmapping or uninstalling leaves the files on disk", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW] }) });
    const { unmount, openTab, panelText } = setup(client);
    await settle();
    openTab("Settings");
    expect(panelText()).toContain("Unmapping this skill set, or uninstalling Skill Sets, leaves the files on disk.");
    await unmount();
  });

  it("explains every refusal code the page can receive in plain English", () => {
    for (const code of [
      "storage_failed",
      "storage_unsupported",
      "not_mapped",
      "picker_failed",
      "no_join",
      "no_publication",
      "content_mismatch",
      "author_mismatch",
      "path_invalid",
      "paths_collide",
    ]) {
      const text = refusalText(createPackageRequestError({ packageError: { code: `skillsets.${code}` } }), "FALLBACK");
      expect(text, code).not.toBe("FALLBACK");
      expect(text, code).not.toContain("skillsets.");
    }
    const collide = refusalText(
      createPackageRequestError({ packageError: { code: "skillsets.paths_collide", details: { path: "readme.md", other: "README.md" } } }),
      "FALLBACK",
    );
    expect(collide).toContain("readme.md and README.md cannot both be shared");
    const invalid = refusalText(
      createPackageRequestError({ packageError: { code: "skillsets.path_invalid", details: { path: ".g\u200cit/config" } } }),
      "FALLBACK",
    );
    expect(invalid).toContain("no .git file or folder in any case");
    expect(invalid).not.toContain("upper and lower case");
  });

  it("unmaps after a confirmation that says the files stay, then offers to map a folder", async () => {
    let mapped = true;
    const client = fakeClient({
      list: () => ({ skillSets: [mapped ? MYFLOW : { ...MYFLOW, folder: null }] }),
      requests: {
        "skillset.get": () => ({
          skillSet: detailOf(MYFLOW, mapped ? {} : { folder: null, lastFolder: MYFLOW.folder, readme: null }),
          sharing: PRIVATE,
        }),
        "skillset.unmap": () => {
          mapped = false;
          return { folder: MYFLOW.folder! };
        },
      },
    });
    const { root, unmount, openTab, buttonNamed, panelText } = setup(client);
    await settle();
    openTab("Settings");

    buttonNamed("Unmap folder")!.click();
    expect(panelText()).toContain("The files stay in /home/someone/myflow.");
    expect(client.calls.some(({ operation }) => operation === "skillset.unmap")).toBe(false);
    buttonNamed("Unmap")!.click();
    await settle();

    const notice = root.querySelector<HTMLElement>(".messages .message--info")!;
    expect(notice.textContent).toContain("Not mapped to a folder. The files are still in /home/someone/myflow.");
    expect(notice.querySelector(".message-close svg")).not.toBeNull();
    expect([...notice.querySelectorAll("button")].map((node) => node.textContent)).toContain("Map a folder");
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("No folder");

    // Map a folder opens the form with the last folder filled in.
    [...notice.querySelectorAll("button")].find((node) => node.textContent === "Map a folder")!.click();
    expect(root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")?.value).toBe("/home/someone/myflow");

    await unmount();
  });

  it("adds a skill set from a typed path after a preview, confirming a git working tree", async () => {
    let created = false;
    const client = fakeClient({
      list: () => ({ skillSets: created ? [MYFLOW] : [] }),
      requests: {
        "skillset.preview": () => ({ preview: { ...READY, gitRoot: "/home/someone" } }),
        "skillset.create": () => {
          created = true;
          return { skillSetId: MYFLOW.id };
        },
      },
    });
    const { root, unmount, buttonNamed, visible } = setup(client);
    await settle();

    root.querySelector<HTMLButtonElement>('button[aria-label="Add skill set"]')!.click();
    expect(visible(".add-panel")).toBe(true);
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/kit";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();

    expect(root.querySelector(".preview")?.textContent).toContain("3 files · 1 script · 1 skill");
    expect(buttonNamed("Add skill set")!.disabled).toBe(true);
    const git = root.querySelector<HTMLInputElement>(".git-warning input")!;
    git.checked = true;
    git.dispatchEvent(new Event("change"));
    expect(buttonNamed("Add skill set")!.disabled).toBe(false);
    buttonNamed("Add skill set")!.click();
    await settle();

    expect(client.calls.find(({ operation }) => operation === "skillset.create")?.payload).toEqual({
      path: "/home/someone/kit",
      confirmGit: true,
    });
    expect(visible(".add-panel")).toBe(false);
    expect(root.querySelector(".skill-set-main h1")?.textContent).toBe("MyFlow");
    await unmount();
  });

  it("explains what a folder is missing and why Add is disabled", async () => {
    const client = fakeClient({
      requests: {
        "skillset.preview": () => ({
          preview: { ...READY, name: null, ready: false, problems: ["manifest_missing", "too_many_files"], truncated: true },
        }),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    buttonNamed("Add a skill set")!.click();
    // Before a preview, the reason is to preview first.
    expect(buttonNamed("Add skill set")!.disabled).toBe(true);
    expect(root.querySelector(".add-reason")?.textContent).toBe("Preview the folder first.");
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/huge";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();

    const problems = root.querySelector(".preview-problems")!.textContent ?? "";
    expect(problems).toContain("There is no skillset.json at the top of the folder.");
    expect(problems).toContain("The folder holds more than 2,000 files that are not ignored.");
    expect(root.querySelector(".add-name")).toBeNull();
    const add = buttonNamed("Add skill set")!;
    expect(add.disabled).toBe(true);
    const reason = root.querySelector<HTMLElement>(".add-reason")!;
    expect(reason.hidden).toBe(false);
    expect(reason.textContent).toBe("Fix the problems above, then Preview again.");
    expect(add.getAttribute("aria-describedby")).toBe(reason.id);
    await unmount();
  });

  it("asks for a name, prefilled from the README heading, and sends it to create skillset.json", async () => {
    let created = false;
    const client = fakeClient({
      list: () => ({ skillSets: created ? [MYFLOW] : [] }),
      requests: {
        "skillset.preview": () => ({
          preview: {
            ...READY,
            name: null,
            ready: false,
            problems: ["manifest_missing"],
            newManifest: { suggestedName: "MyFlow skills", writesReadme: false },
          },
        }),
        "skillset.create": () => {
          created = true;
          return { skillSetId: MYFLOW.id };
        },
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    buttonNamed("Add a skill set")!.click();
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/kit";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();

    expect(root.querySelector(".preview-problems")).toBeNull();
    const name = root.querySelector<HTMLInputElement>(".add-name")!;
    expect(name.value).toBe("MyFlow skills");
    expect(root.querySelector(".add-explain")?.textContent).toBe(
      "Cloudless will create skillset.json in this folder with this name.",
    );
    const add = buttonNamed("Add skill set")!;
    expect(add.disabled).toBe(false);
    expect(root.querySelector<HTMLElement>(".add-reason")!.hidden).toBe(true);

    // An empty, long or two-line name disables Add and says why; a valid one enables it again.
    name.value = "  ";
    name.dispatchEvent(new Event("input"));
    expect(add.disabled).toBe(true);
    expect(root.querySelector(".add-reason")?.textContent).toBe("Enter a name for the skill set.");
    name.value = "x".repeat(81);
    name.dispatchEvent(new Event("input"));
    expect(add.disabled).toBe(true);
    expect(root.querySelector(".add-reason")?.textContent).toBe("Shorten the name to 80 characters on one line.");
    name.value = "Team skills";
    name.dispatchEvent(new Event("input"));
    expect(add.disabled).toBe(false);
    const description = root.querySelector<HTMLTextAreaElement>(".add-description")!;
    description.value = "d".repeat(1001);
    description.dispatchEvent(new Event("input"));
    expect(add.disabled).toBe(true);
    expect(root.querySelector(".add-reason")?.textContent).toBe("Shorten the description to 1,000 characters.");
    description.value = " Our workflow. ";
    description.dispatchEvent(new Event("input"));
    expect(add.disabled).toBe(false);
    add.click();
    await settle();

    expect(client.calls.find(({ operation }) => operation === "skillset.create")?.payload).toEqual({
      path: "/home/someone/kit",
      confirmGit: false,
      name: "Team skills",
      description: "Our workflow.",
    });
    expect(root.querySelector(".skill-set-main h1")?.textContent).toBe("MyFlow");
    await unmount();
  });

  it("prefills the folder name and says a README is created too, then asks for a new preview if a file appeared", async () => {
    const client = fakeClient({
      requests: {
        "skillset.preview": () => ({
          preview: {
            ...READY,
            name: null,
            ready: false,
            problems: ["manifest_missing", "readme_missing"],
            newManifest: { suggestedName: "kit", writesReadme: true },
          },
        }),
        "skillset.create": () => {
          throw createPackageRequestError({
            packageError: { code: "skillsets.file_exists", details: { path: "skillset.json" } },
          });
        },
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    buttonNamed("Add a skill set")!.click();
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/kit";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();

    expect(root.querySelector<HTMLInputElement>(".add-name")!.value).toBe("kit");
    expect(root.querySelector(".add-explain")?.textContent).toContain("Cloudless will also create a short one");
    expect(client.calls.find(({ operation }) => operation === "skillset.create")).toBeUndefined();
    buttonNamed("Add skill set")!.click();
    await settle();
    expect(client.calls.find(({ operation }) => operation === "skillset.create")?.payload).toEqual({
      path: "/home/someone/kit",
      confirmGit: false,
      name: "kit",
    });
    expect(root.querySelector(".add-error")?.textContent).toBe(
      "skillset.json is in the folder now, and Cloudless never replaces it. Preview the folder again.",
    );
    expect(buttonNamed("Add skill set")!.disabled).toBe(true);
    expect(root.querySelector(".add-reason")?.textContent).toBe("Preview the folder first.");
    await unmount();
  });

  it("keeps refusing an invalid skillset.json and says how to fix it", async () => {
    const client = fakeClient({
      requests: {
        "skillset.preview": () => ({
          preview: { ...READY, name: null, ready: false, problems: ["manifest_not_json"] },
        }),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    buttonNamed("Add a skill set")!.click();
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/broken";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();

    expect(root.querySelector(".preview-problems")?.textContent).toContain("skillset.json is not valid JSON.");
    const hint = root.querySelector(".preview-hint")!;
    expect(hint.textContent).toContain("Cloudless does not change a skillset.json that is already there.");
    expect(hint.querySelector("code")?.textContent).toBe('{"name": "My skills"}');
    expect(root.querySelector(".add-name")).toBeNull();
    expect(buttonNamed("Add skill set")!.disabled).toBe(true);
    expect(root.querySelector(".add-reason")?.textContent).toBe("Fix skillset.json as described above, then Preview again.");
    await unmount();
  });

  it("explains a refused folder", async () => {
    const client = fakeClient({
      requests: {
        "skillset.preview": () => {
          throw createPackageRequestError({
            packageError: { code: "skillsets.mapping_refused", details: { reason: "overlapping_mapping" } },
          });
        },
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    buttonNamed("Add a skill set")!.click();
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/mapped";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();
    expect(root.querySelector(".add-error")?.textContent).toBe(
      "This folder is mapped already, or it contains or is inside a mapped folder.",
    );
    await unmount();
  });

  it("previews the folder the native chooser selected, and explains a build without one", async () => {
    let refuse = false;
    const client = fakeClient({
      requests: { "skillset.preview": () => ({ preview: READY }) },
      picker: () => {
        if (refuse) {
          throw createPackageRequestError({ packageError: { code: "skillsets.picker_unavailable" } });
        }
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    buttonNamed("Add a skill set")!.click();
    buttonNamed("Choose folder…")!.click();
    await settle();
    await client.emit("picker.choose", { outcome: "selected", path: "/home/someone/kit" });
    await settle();
    expect(client.calls.find(({ operation }) => operation === "skillset.preview")?.payload).toEqual({
      path: "/home/someone/kit",
    });
    expect(root.querySelector(".preview-name")?.textContent).toBe("Kit");

    refuse = true;
    buttonNamed("Choose folder…")!.click();
    await settle();
    expect(root.querySelector(".add-error")?.textContent).toBe(
      "This build has no folder chooser. Type the folder's path instead.",
    );
    await unmount();
  });

  it("shows a folder problem as a message that closes with an X", async () => {
    const broken: SkillSetSummary = { ...MYFLOW, problem: "manifest_invalid" };
    const client = fakeClient({
      list: () => ({ skillSets: [broken] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(broken, { manifestProblems: ["name_missing"] }), sharing: PRIVATE }),
      },
    });
    const { root, unmount } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("Needs attention");
    const warning = root.querySelector<HTMLElement>(".message--warning")!;
    expect(warning.textContent).toContain("skillset.json needs a \"name\".");
    warning.querySelector<HTMLButtonElement>(".message-close")!.click();
    expect(root.querySelector(".message--warning")).toBeNull();
    await unmount();
  });

  it("reports skills outside skills/ as a message that closes with an X", async () => {
    let outside = 21;
    const client = fakeClient({
      list: () => ({ skillSets: [MYFLOW] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW, { outsideSkills: outside }), sharing: PRIVATE }),
      },
    });
    const { root, unmount } = setup(client);
    await settle();
    const warning = root.querySelector<HTMLElement>(".message--warning")!;
    expect(warning.textContent).toContain("Found 21 skills that aren't at skills/<name>/SKILL.md. Skill Sets only reads skills there.");
    expect(warning.textContent).toContain("Configuration tab");
    expect(warning.textContent).toContain("runtime.guide");
    expect(warning.textContent).not.toContain("Dismiss");
    expect(warning.querySelector("button")?.textContent).toBe("");
    const close = warning.querySelector<HTMLButtonElement>(".message-close")!;
    expect(close.getAttribute("aria-label")).toBe("Close message");
    expect(close.querySelector("svg")).not.toBeNull();
    close.click();
    expect(root.querySelector(".message--warning")).toBeNull();
    await unmount();

    outside = 1;
    const again = setup(client);
    await settle();
    expect(again.root.querySelector(".message--warning")?.textContent).toContain("Found 1 skill that isn't at skills/<name>/SKILL.md.");
    await again.unmount();

    outside = 0;
    const none = setup(client);
    await settle();
    expect(none.root.querySelector(".message--warning")).toBeNull();
    await none.unmount();
  });

  it("lists again when the Backend says the skill sets changed", async () => {
    let skillSets: SkillSetSummary[] = [];
    const client = fakeClient({ list: () => ({ skillSets }) });
    const { root, unmount, visible } = setup(client);
    await settle();
    expect(visible(".empty-state")).toBe(true);

    skillSets = [MYFLOW];
    await client.emit(CHANGED, {});
    await settle();

    expect(visible(".empty-state")).toBe(false);
    expect(root.querySelectorAll(".list-row")).toHaveLength(1);

    await unmount();
  });

  it("rescans the selected skill set when the page regains focus", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW] }) });
    const { unmount } = setup(client);
    await settle();
    const gets = () => client.calls.filter(({ operation }) => operation === "skillset.get").length;
    expect(gets()).toBe(1);
    window.dispatchEvent(new Event("focus"));
    await settle();
    expect(gets()).toBe(2);
    await unmount();
    window.dispatchEvent(new Event("focus"));
    await settle();
    expect(gets()).toBe(2);
  });

  it("shows a failure as a message that closes with an X", async () => {
    const client = fakeClient({
      list: () => {
        throw createPackageRequestError({ packageError: { code: "skillsets.storage_failed", retryable: true } });
      },
    });
    const { root, unmount } = setup(client);
    await settle();

    const message = root.querySelector<HTMLElement>('.messages [role="alert"]')!;
    expect(message.textContent).toContain("Cloudless could not read or save this Package's data on this computer. Try again.");
    const close = message.querySelector<HTMLButtonElement>(".message-close")!;
    expect(close.getAttribute("aria-label")).toBe("Close message");
    expect(close.textContent).toBe("");
    expect(close.querySelector("svg")).not.toBeNull();

    close.click();
    expect(root.querySelector(".messages .message")).toBeNull();

    await unmount();
  });

  it("restores the remembered panel layout", async () => {
    const client = fakeClient({ remembered: { layout: { "skill-sets": { width: 300, collapsed: true } } } });
    const { unmount, panel } = setup(client);
    expect(panel().dataset.collapsed).toBe("false");
    await settle();

    expect(panel().dataset.collapsed).toBe("true");
    expect(panel().style.getPropertyValue("--cloudless-panel-width")).toBe("300px");

    await unmount();
  });

  it("remembers a changed layout through the Backend before the mount goes away", async () => {
    const saved: UiState[] = [];
    const client = fakeClient({ saved });
    const { unmount, panel } = setup(client);
    await settle();

    panel().querySelector<HTMLButtonElement>(".cloudless-panel-chevron")!.click();
    await unmount();

    expect(saved).toEqual([{ layout: { "skill-sets": { width: 248, collapsed: true } } }]);
  });

  it("aborts the pending list and removes content and styles on unmount, idempotently", async () => {
    let observed: AbortSignal | undefined;
    const client = fakeClient({
      list: (_payload, signal) => {
        observed = signal;
        return new Promise<never>(() => undefined);
      },
    });
    const { root, unmount, sheetsBefore } = setup(client);
    await settle();
    await unmount();
    await unmount();

    expect(observed?.aborted).toBe(true);
    expect(root.childElementCount).toBe(0);
    expect(root.adoptedStyleSheets).toHaveLength(sheetsBefore);
  });
});

describe("Sharing", () => {
  const shared = { ...MYFLOW, sharing: "shared" as const, revision: 2 };
  const REVISIONS: Revision[] = [
    {
      revisionId: R2, number: 2, parentId: R1, publisher: "Ana", publisherKey: "a".repeat(64),
      sentAt: LATEST.sentAt, summary: "Clearer README", changesScripts: false, signed: true, fileCount: 4,
      latest: true, base: true, branch: null,
    },
    {
      revisionId: R1, number: 1, parentId: null, publisher: "Ben", publisherKey: "b".repeat(64),
      sentAt: LATEST.sentAt - 60_000, summary: "", changesScripts: true, signed: true, fileCount: 3,
      latest: false, base: false, branch: null,
    },
  ];

  it("shares a private skill set after a confirmation that says it can't be undone", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [MYFLOW] }),
      requests: { "skillset.share": () => ({ operationId: "c".repeat(32) }) },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();

    buttonNamed("Share…")!.click();
    const dialog = root.querySelector<HTMLElement>('[aria-label="Share"]')!;
    expect(dialog.textContent).toContain("Share MyFlow with the Workspace?");
    expect(dialog.textContent).toContain("Sharing can't be undone. Members keep every revision they receive. You can stop publishing later.");
    buttonNamed("Share")!.click();
    await settle();
    expect(client.calls.filter(({ operation }) => operation === "skillset.share")).toEqual([
      { operation: "skillset.share", payload: { skillSetId: MYFLOW.id } },
    ]);
    expect(root.querySelector('[aria-label="Share"]')).toBeNull();

    await unmount();
  });

  it("explains that sharing waits for the Workspace creator, in a message that closes with an X", async () => {
    const waiting: Sharing = {
      ...PRIVATE,
      publication: { operationId: "c".repeat(32), kind: "share", state: "ready", errorCode: "capability_unavailable", waitingForCreator: true },
    };
    const client = fakeClient({
      list: () => ({ skillSets: [MYFLOW] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: waiting }),
        "skillset.publication.cancel": () => ({}),
      },
    });
    const { root, unmount, buttonNamed, main } = setup(client);
    await settle();

    const note = root.querySelector<HTMLElement>(".message")!;
    expect(note.textContent?.startsWith("Before anyone can share skill sets, the person who created this Workspace needs to install")).toBe(true);
    expect(note.textContent).not.toContain("The Workspace creator created this Workspace.");
    expect(note.textContent).toContain("needs to install the Skill Sets Package once");
    expect(note.textContent).toContain("MyFlow stays private and keeps working for your agents.");
    expect(buttonNamed("Share…")).toBeUndefined();
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("Private · only you · /home/someone/myflow");
    buttonNamed("Stop sharing")!.click();
    await settle();
    expect(client.calls.some(({ operation }) => operation === "skillset.publication.cancel")).toBe(true);
    root.querySelector<HTMLButtonElement>(".message-close")!.click();
    expect(root.querySelector(".message")).toBeNull();

    await unmount();
  });

  it("publishes with a summary of at most 280 characters and explains a stale base", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [shared] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: SHARED }),
        "skillset.revisions": () => ({ revisions: REVISIONS, truncated: false }),
        "skillset.publish": () => {
          throw createPackageRequestError({
            packageError: { code: "skillsets.not_on_latest", details: { latestNumber: 3, baseNumber: 2 } },
          });
        },
      },
    });
    const { root, unmount, buttonNamed, main } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("Revision 2");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe(
      "Shared with the Workspace · revision 2 by Ana · /home/someone/myflow",
    );

    buttonNamed("Publish…")!.click();
    const dialog = root.querySelector<HTMLElement>('[aria-label="Publish"]')!;
    expect(dialog.querySelector("h2")?.textContent).toBe("Publish revision 3 of MyFlow");
    expect(dialog.textContent).toContain("Based on revision 2 by Ana. Signed with your key and sent to everyone in the Workspace.");
    const input = dialog.querySelector<HTMLInputElement>("input")!;
    const publish = buttonNamed("Publish")!;
    expect(publish.disabled).toBe(true);
    input.value = "x".repeat(281);
    input.dispatchEvent(new Event("input"));
    expect(publish.disabled).toBe(true);
    expect(dialog.querySelector(".summary-count")?.textContent).toBe("281 / 280");
    input.value = "Clearer steps";
    input.dispatchEvent(new Event("input"));
    expect(publish.disabled).toBe(false);
    publish.click();
    await settle();
    expect(client.calls.find(({ operation }) => operation === "skillset.publish")?.payload).toEqual({
      skillSetId: MYFLOW.id,
      summary: "Clearer steps",
    });
    expect(root.querySelector(".message--error")?.textContent).toContain(
      "Can't publish yet: revision 3 is newer than your copy.",
    );

    await unmount();
  });

  it("lists revisions with number, time sent, publisher, summary, script changes and signature", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [shared] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: SHARED }),
        "skillset.revisions": () => ({ revisions: REVISIONS, truncated: false }),
      },
    });
    const { root, unmount, openTab } = setup(client);
    await settle();
    openTab("Revisions");

    const items = [...root.querySelectorAll<HTMLElement>(".revision")];
    expect(items.map((item) => item.dataset.revision)).toEqual(["2", "1"]);
    expect(items[0]!.textContent).toContain("Revision 2LatestYour copy");
    expect(items[0]!.querySelector(".revision-summary")?.textContent).toBe("Clearer README");
    expect(items[0]!.querySelector(".revision-meta")?.textContent).toMatch(
      /^Sent \d{4}-\d{2}-\d{2} \d{2}:\d{2} · by Ana · based on revision 1 · 4 files signed$/,
    );
    expect(items[0]!.querySelector(".tag--script")).toBeNull();
    expect(items[1]!.querySelector(".tag--script")?.textContent).toBe("changes scripts");
    expect(items[1]!.textContent).toContain("by Ben");

    await unmount();
  });

  it("joins an available skill set after reviewing its files and scripts", async () => {
    const available: SkillSetSummary = { ...DESIGN, sharing: "available", revision: 2 };
    const review: Review = {
      folder: "/home/someone/new-kit",
      folderExists: false,
      gitRoot: null,
      revisionId: R2,
      number: 2,
      name: "Design kit",
      files: [
        { path: "README.md", size: 10, executable: false, script: false, secrets: [], checked: true },
        { path: "install", size: 20, executable: true, script: true, secrets: [], checked: false },
      ],
      scripts: 1,
      bytes: 30,
    };
    const client = fakeClient({
      list: () => ({ skillSets: [available] }),
      requests: {
        "skillset.get": () => ({
          skillSet: detailOf(DESIGN, { lastFolder: null, agentEnabled: false }),
          sharing: { ...PRIVATE, state: "available", latest: LATEST },
        }),
        "skillset.revisions": () => ({ revisions: REVISIONS, truncated: false }),
        "skillset.join.preview": () => ({ review }),
        "skillset.join": () => ({ folder: review.folder }),
      },
    });
    const { root, unmount, buttonNamed, main, visible } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("AvailableRevision 2");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("Available · revision 2 by Ana · not on this computer");
    expect(visible(".tabs")).toBe(false);

    buttonNamed("Join…")!.click();
    const input = root.querySelector<HTMLInputElement>(".join-panel input")!;
    input.value = "/home/someone/new-kit";
    input.dispatchEvent(new Event("input"));
    expect(buttonNamed("Join and download")!.disabled).toBe(true);
    buttonNamed("Review")!.click();
    await settle();
    const panel = root.querySelector<HTMLElement>(".join-panel")!;
    expect(panel.textContent).toContain("Cloudless creates this folder.");
    expect(panel.querySelector('tr[data-path="install"] .tag--script')).not.toBeNull();
    expect(panel.textContent).toContain("This revision has 1 script.");
    buttonNamed("Join and download")!.click();
    await settle();
    expect(client.calls.find(({ operation }) => operation === "skillset.join")?.payload).toEqual({
      skillSetId: DESIGN.id,
      path: "/home/someone/new-kit",
      revisionId: R2,
      confirmGit: false,
    });

    await unmount();
  });

  it("shows what a join waits for", async () => {
    const joining: SkillSetSummary = { ...DESIGN, sharing: "available", revision: 2, joining: true };
    const client = fakeClient({
      list: () => ({ skillSets: [joining] }),
      requests: {
        "skillset.get": () => ({
          skillSet: detailOf(DESIGN),
          sharing: {
            ...PRIVATE,
            state: "available",
            latest: LATEST,
            join: { folder: "/home/someone/new-kit", revisionId: R2, progress: "waiting_for_key", present: 0, total: 2, errorCode: null },
          },
        }),
        "skillset.revisions": () => ({ revisions: REVISIONS, truncated: false }),
      },
    });
    const { root, unmount } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("JoiningRevision 2");
    expect(root.querySelector(".message")?.textContent).toContain("Waiting for the key");

    await unmount();
  });
});

describe("Markdown rendering", () => {
  it("keeps only http, https and relative links", () => {
    for (const url of ["https://example.com", "http://example.com/x", "docs/a.md", "#section", "../up.md", "/abs/path"]) {
      expect(safeLink(url), url).toBe(true);
    }
    for (const url of ["javascript:alert(1)", "JAVASCRIPT:x", "data:text/html,x", "vbscript:x", "file:///etc/passwd", "mailto:a@b.c", "//evil.example/x"]) {
      expect(safeLink(url), url).toBe(false);
    }
  });

  it("never passes raw HTML through", () => {
    const html = renderMarkdown('<img src=x onerror="alert(1)">\n\n<a href="javascript:x">x</a>');
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<a ");
    expect(html).toContain("&lt;img");
  });
});

describe("Incoming revisions", () => {
  const R3 = "3".repeat(64);
  const shared: SkillSetSummary = { ...MYFLOW, sharing: "shared", revision: 3 };
  const BEHIND: Sharing = {
    ...PRIVATE,
    state: "shared",
    latest: { ...LATEST, revisionId: R3, number: 3 },
    baseRevisionId: R2,
    baseNumber: 2,
    onLatest: false,
  };
  const incoming = (state: "held" | "needs_ack" | "applying" | "failed", overrides: Partial<NonNullable<Sharing["incoming"]>> = {}) => ({
    state,
    revision: { ...LATEST, revisionId: R3, number: 3 },
    summary: "New CLI",
    changesScripts: state === "needs_ack",
    changed: 2,
    overlapping: [],
    progress: null,
    present: 0,
    total: 0,
    errorCode: null,
    errorPath: null,
    ...overrides,
  });
  const REVIEW: IncomingReview = {
    revisionId: R3,
    number: 3,
    sentAt: LATEST.sentAt,
    publisher: "Ana",
    summary: "New CLI",
    baseNumber: 2,
    folder: "/home/someone/myflow",
    state: "needs_ack",
    changes: [
      { path: "config.txt", change: "added", script: false, executable: false, size: 40, secrets: [{ line: 1, label: "Assigned token" }], checked: true },
      { path: "skills/plan/scripts/cli.mjs", change: "modified", script: true, executable: false, size: 20, secrets: [], checked: false },
    ],
    scripts: 1,
    acknowledged: false,
    edits: [],
    editsToken: "e".repeat(64),
    overlapping: [],
  };

  it("holds a revision while the copy has edits, and overwrites them only after confirming the list", async () => {
    const held: Sharing = { ...BEHIND, edits: 2, incoming: incoming("held", { overlapping: ["README.md"] }) };
    const review: IncomingReview = {
      ...REVIEW,
      state: "held",
      edits: [
        { path: "README.md", change: "modified", script: false },
        { path: "mine.md", change: "added", script: false },
      ],
      overlapping: ["README.md"],
    };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...shared, incoming: "held", edited: true }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: held }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
        "skillset.files": () => ({
          ...FILES,
          localEdits: review.edits,
          incoming: [{ path: "README.md", change: "modified", script: false }, { path: "new.md", change: "added", script: false }],
          incomingNumber: 3,
        }),
        "skillset.review": () => ({ review }),
        "skillset.apply.overwrite": () => ({}),
      },
    });
    const { root, unmount, buttonNamed, panelText } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("HeldRevision 3");
    const note = root.querySelector<HTMLElement>(".message")!;
    expect(note.textContent).toContain("Revision 3 from Ana is waiting.");
    expect(note.textContent).toContain("isn't applied, because your copy has 2 unpublished edits. It also changes README.md, which you edited.");
    expect(note.textContent).toContain("To publish your edits, you need revision 3 first.");

    // Show my edits: the Files tab, only the edits, marked.
    buttonNamed("Show my edits")!.click();
    const rows = [...root.querySelectorAll<HTMLElement>(".file-table tbody tr")];
    expect(rows.map((row) => row.dataset.path)).toEqual(["README.md", "mine.md"]);
    expect(rows[0]!.textContent).toContain("edited here");
    expect(rows[0]!.textContent).toContain("modified in rev 3");
    expect(rows[1]!.textContent).toContain("added here");
    expect(panelText()).toContain("Showing your edits only");
    buttonNamed("Show all files")!.click();
    expect(root.querySelector('.file-table tr[data-path="new.md"]')?.textContent).toContain("added in rev 3");

    buttonNamed("Apply and overwrite my edits")!.click();
    await settle();
    const dialog = root.querySelector<HTMLElement>('[aria-label="Overwrite your edits"]')!;
    expect(dialog.querySelector("h2")?.textContent).toBe("Apply revision 3 and overwrite your edits?");
    expect(dialog.textContent).toContain("Your 2 unpublished changes in /home/someone/myflow will be lost.");
    expect(dialog.textContent).toContain("README.mdedited here — replaced");
    expect(dialog.textContent).toContain("mine.mdadded here — deleted");
    expect(dialog.textContent).toContain("also changes 1 script. Overwriting acknowledges them");
    buttonNamed("Overwrite and apply")!.click();
    await settle();
    expect(client.calls.find(({ operation }) => operation === "skillset.apply.overwrite")?.payload).toEqual({
      skillSetId: MYFLOW.id,
      revisionId: R3,
      editsToken: "e".repeat(64),
      acknowledgeScripts: true,
    });

    // Keep holding closes the message until the state changes.
    buttonNamed("Keep holding")!.click();
    expect(root.querySelector(".message")).toBeNull();

    await unmount();
  });

  it("waits for acknowledgement of script changes and lists the files, scripts and possible secrets", async () => {
    const waiting: Sharing = { ...BEHIND, incoming: incoming("needs_ack") };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...shared, incoming: "needs_ack" }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: waiting }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
        "skillset.review": () => ({ review: REVIEW }),
        "skillset.acknowledge": () => ({}),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("ScriptsRevision 3");
    expect(root.querySelector(".message")?.textContent).toContain(
      "Revision 3 from Ana changes scripts.",
    );
    buttonNamed("Review script changes")!.click();
    await settle();
    const dialog = root.querySelector<HTMLElement>('[aria-label="Review revision"]')!;
    expect(dialog.querySelector("h2")?.textContent).toBe("Review revision 3 of MyFlow");
    expect(dialog.textContent).toContain("From Ana");
    expect(dialog.textContent).toContain("“New CLI”");
    const items = [...dialog.querySelectorAll<HTMLElement>(".review-list li")];
    expect(items.map((item) => item.querySelector("code")?.textContent)).toEqual(["config.txt", "skills/plan/scripts/cli.mjs"]);
    expect(items[0]!.querySelector(".secret-line")?.textContent).toBe("Possible secret on line 1: Assigned token");
    expect(items[1]!.classList.contains("is-script")).toBe(true);
    expect(dialog.textContent).toContain("Files not downloaded yet were not checked for possible secrets.");
    buttonNamed("Acknowledge and apply")!.click();
    await settle();
    expect(client.calls.find(({ operation }) => operation === "skillset.acknowledge")?.payload).toEqual({
      skillSetId: MYFLOW.id,
      revisionId: R3,
    });

    await unmount();
  });

  it("says when a revision is being applied, and when one stopped at a changed file", async () => {
    let sharing: Sharing = { ...BEHIND, incoming: incoming("applying", { progress: "fetching", present: 1, total: 3 }) };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...shared, incoming: sharing.incoming?.state ?? null }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
        "skillset.apply.dismiss": () => ({}),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(root.querySelector(".message")?.textContent).toContain(
      "Applying revision 3 from Ana: downloading files, 1 of 3.",
    );
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("ApplyingRevision 3");
    sharing = { ...BEHIND, incoming: incoming("failed", { errorCode: "folder_changed", errorPath: "run.sh" }) };
    window.dispatchEvent(new Event("focus"));
    await settle();
    const note = root.querySelector<HTMLElement>(".message")!;
    expect(note.textContent).toContain("Revision 3 from Ana wasn't applied. run.sh changed in /home/someone/myflow");
    expect(note.textContent).toContain("it never overwrites a change it hasn't seen.");
    expect(buttonNamed("Dismiss")).toBeUndefined();
    buttonNamed("Try again")!.click();
    await settle();
    expect(client.calls.some(({ operation }) => operation === "skillset.apply.dismiss")).toBe(true);

    await unmount();
  });

  it("says a file of your own is in the way of a new path, without offering to overwrite it", async () => {
    const sharing: Sharing = { ...BEHIND, incoming: incoming("failed", { errorCode: "path_exists", errorPath: "skills/new/SKILL.md" }) };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...shared, incoming: "failed" }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
        "skillset.apply.dismiss": () => ({}),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    const note = root.querySelector<HTMLElement>(".message")!;
    expect(note.textContent).toContain(
      "Revision 3 from Ana wasn't applied. skills/new/SKILL.md is already in the folder, and revision 3 now shares it. Move or rename your copy, then Try again.",
    );
    expect(note.textContent).not.toContain("changed in");
    expect(buttonNamed("Apply and overwrite my edits")).toBeUndefined();
    buttonNamed("Try again")!.click();
    await settle();
    expect(client.calls.some(({ operation }) => operation === "skillset.apply.dismiss")).toBe(true);

    await unmount();
  });

  it("shows local edits on the latest revision with a Publish button", async () => {
    const edited: Sharing = { ...SHARED, edits: 1 };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...shared, revision: 2, edited: true }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: edited }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("EditedRevision 2");
    expect(root.querySelector(".message")?.textContent).toContain(
      "Your copy differs from revision 2. 1 file edited, added or removed in /home/someone/myflow. Teammates won't get these until you publish.",
    );
    buttonNamed("Publish revision 3")!.click();
    expect(root.querySelector('[aria-label="Publish"] h2')?.textContent).toBe("Publish revision 3 of MyFlow");

    await unmount();
  });
});

describe("Split history", () => {
  const R3 = "3".repeat(64);
  const BEN = { revisionId: R3, number: 2, sentAt: LATEST.sentAt + 60_000, publisher: "Ben" };
  const split: Sharing = {
    ...SHARED,
    latest: BEN,
    baseRevisionId: R3,
    split: { fromNumber: 1, others: [LATEST], otherCount: 1 },
  };
  const revision = (id: string, number: number, publisher: string, more: Partial<Revision>): Revision => ({
    revisionId: id, number, parentId: number === 1 ? null : R1, publisher, publisherKey: "a".repeat(64),
    sentAt: LATEST.sentAt, summary: "", changesScripts: false, signed: true, fileCount: 3,
    latest: false, base: false, branch: null, ...more,
  });
  const listed = { ...MYFLOW, sharing: "shared" as const, revision: 2, split: true };

  it("says where the history split and who is the latest, with Compare and Publish on top", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [listed] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: split }),
        "skillset.revisions": () => ({
          revisions: [
            revision(R3, 2, "Ben", { latest: true, base: true }),
            revision(R2, 2, "Ana", { branch: "other" }),
            revision(R1, 1, "Ana", {}),
          ],
          truncated: false,
        }),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("SplitRevision 2");
    const note = root.querySelector<HTMLElement>(".message")!;
    expect(note.textContent).toContain(
      "The history split at revision 1. Ana and Ben both published revision 2 from it. Everyone sees Ben's as the latest; Ana's stays in the list. Publishing a new revision resolves the split.",
    );

    buttonNamed("Compare the two")!.click();
    const items = [...root.querySelectorAll<HTMLElement>(".revision")];
    expect(items.map((item) => item.classList.contains("is-branch"))).toEqual([false, true, false]);
    expect(items[0]!.textContent).toContain("Revision 2LatestYour copy");
    expect(items[1]!.textContent).toContain("Revision 2Other branch");

    buttonNamed("Publish on top")!.click();
    expect(root.querySelector('[aria-label="Publish"] h2')?.textContent).toBe("Publish revision 3 of MyFlow");
    expect(root.querySelector('[aria-label="Publish"]')?.textContent).toContain(
      "Based on revision 2 by Ben. Signed with your key and sent to everyone in the Workspace. This resolves the split with Ana's revision 2.",
    );
    buttonNamed("Cancel")!.click();

    root.querySelector<HTMLButtonElement>(".message-close")!.click();
    expect(root.querySelector(".message")).toBeNull();

    await unmount();
  });

  it("offers no Publish on top while the copy is on the other branch", async () => {
    const behind: Sharing = {
      ...split,
      baseRevisionId: R2,
      onLatest: false,
      incoming: {
        state: "held", revision: BEN, summary: "", changesScripts: false, changed: 1, overlapping: [],
        progress: null, present: 0, total: 0, errorCode: null, errorPath: null,
      },
      edits: 1,
    };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...listed, incoming: "held" as const, edited: true }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: behind }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("HeldSplitRevision 2");
    const notes = [...root.querySelectorAll<HTMLElement>(".message")].map((note) => note.textContent ?? "");
    expect(notes[0]).toContain("The history split at revision 1.");
    expect(notes[1]).toContain("Revision 2 from Ben is waiting.");
    expect(buttonNamed("Publish on top")).toBeUndefined();
    expect(buttonNamed("Compare the two")).toBeDefined();

    await unmount();
  });

  it("marks a closed branch as merged once someone publishes on top", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...listed, revision: 3, split: false }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: SHARED }),
        "skillset.revisions": () => ({
          revisions: [
            revision("4".repeat(64), 3, "Ben", { latest: true, base: true, parentId: R3 }),
            revision(R3, 2, "Ben", {}),
            revision(R2, 2, "Ana", { branch: "merged" }),
            revision(R1, 1, "Ana", {}),
          ],
          truncated: false,
        }),
      },
    });
    const { root, unmount, openTab } = setup(client);
    await settle();
    expect(root.querySelector(".list-row .badges")?.textContent).toBe("Revision 3");
    expect(root.querySelector(".message")).toBeNull();
    openTab("Revisions");
    const items = [...root.querySelectorAll<HTMLElement>(".revision")];
    expect(items[2]!.classList.contains("is-branch")).toBe(true);
    expect(items[2]!.textContent).toContain("Revision 2Merged branch");

    await unmount();
  });

  it("words other splits, and more branches than one revision can close", () => {
    const ana = LATEST;
    const cy = { ...LATEST, revisionId: "5".repeat(64), number: 4, publisher: "Cy" };
    expect(splitText({ fromNumber: 1, others: [ana], otherCount: 1 }, { ...BEN, publisher: "Ana" })).toBe(
      "The history split at revision 1. Ana published revision 2 twice from it. Everyone sees the later one as the latest; the other stays in the list. Publishing a new revision resolves the split.",
    );
    expect(splitText({ fromNumber: 1, others: [cy, ana], otherCount: 2 }, { ...BEN, number: 3 })).toBe(
      "The history split at revision 1. Cy and Ana published on 2 other branches. Everyone sees revision 3 by Ben as the latest; they stay in the list. Publishing a new revision resolves the split.",
    );
    expect(splitText({ fromNumber: null, others: [ana], otherCount: 17 }, BEN)).toBe(
      "The history split. Ana published on 17 other branches. Everyone sees revision 2 by Ben as the latest; they stay in the list. Publishing a new revision closes the 16 newest branches; publish again to close the rest.",
    );
  });
});

describe("Skills tab, sharing icon, buttons and settings", () => {
  const SKILLS = [
    { name: "plan", description: "Produce the plan.", path: "skills/plan", problem: null },
    { name: "verify", description: null, path: "skills/verify", problem: "description_missing" as const },
  ];
  const sharedSummary: SkillSetSummary = { ...MYFLOW, sharing: "shared", revision: 2 };
  const PRIMARY = "cloudless-control--primary";
  const primaries = (root: ShadowRoot) =>
    [...root.querySelectorAll<HTMLButtonElement>(`button.${PRIMARY}`)].filter((node) => node.closest("[hidden]") === null);

  it("lists the skills in their own tab, with the count, name on the left and description on the right", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [MYFLOW] }),
      requests: { "skillset.get": () => ({ skillSet: detailOf(MYFLOW, { skills: SKILLS }), sharing: PRIVATE }) },
    });
    const { root, unmount, openTab, panelText } = setup(client);
    await settle();

    const tabs = [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')].map((tab) => tab.textContent);
    expect(tabs).toEqual(["README", "Skills (2)", "Files (4)", "Revisions", "Settings"]);
    expect(panelText()).not.toContain("Produce the plan.");

    openTab("Skills");
    const rows = [...root.querySelectorAll<HTMLElement>('[role="tabpanel"] .skill-list > .skill-row')];
    expect(rows).toHaveLength(2);
    const [plan, verify] = rows;
    expect(plan!.querySelector(".skill-head .skill-name")?.textContent).toBe("plan");
    expect(plan!.querySelector(".skill-head .skill-path")?.textContent).toBe("skills/plan");
    expect(plan!.querySelector(".skill-body .skill-description")?.textContent).toBe("Produce the plan.");
    expect(verify!.querySelector(".skill-body .skill-description")).toBeNull();
    expect(verify!.querySelector(".skill-body .skill-problem")?.textContent).toBe("SKILL.md front matter has no description.");

    // Two columns that wrap into one on a narrow window, with room between the skills.
    const rule = (selector: string): string => {
      const at = PACKAGE_STYLES.indexOf(`${selector} {`);
      expect(at, selector).toBeGreaterThanOrEqual(0);
      return PACKAGE_STYLES.slice(at, PACKAGE_STYLES.indexOf("}", at));
    };
    expect(rule(".skill-row")).toContain("flex-wrap: wrap");
    expect(rule(".skill-row")).toMatch(/padding-block: 1/);
    expect(rule(".skill-head")).toContain("flex: 1 1");
    expect(rule(".skill-body")).toContain("flex: 2.2 1");

    await unmount();
  });

  it("says when a skill set has no skills, or no folder", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW, DESIGN] }) });
    const { root, unmount, openTab, panelText } = setup(client);
    await settle();
    openTab("Skills");
    expect(panelText()).toContain("No skills yet. A skill is a folder skills/<name>/ with a SKILL.md.");
    root.querySelectorAll<HTMLButtonElement>(".list-row")[1]!.click();
    await settle();
    expect(root.querySelector('[role="tab"][data-tab="skills"]')?.textContent).toBe("Skills");
    expect(panelText()).toContain("Not mapped to a folder.");
    await unmount();
  });

  it("marks a shared skill set with the sharing icon, not a pill", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [sharedSummary, DESIGN] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: SHARED }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
      },
    });
    const { root, unmount } = setup(client);
    await settle();

    const [sharedRow, privateRow] = [...root.querySelectorAll<HTMLElement>(".list-row")];
    const mark = sharedRow!.querySelector<HTMLElement>(".shared-icon")!;
    expect(mark).not.toBeNull();
    expect(mark.getAttribute("role")).toBe("img");
    expect(mark.getAttribute("aria-label")).toBe("Shared with the Workspace");
    expect(mark.title).toBe("Shared with the Workspace");
    const drawing = mark.querySelector("svg")!;
    expect(drawing.getAttribute("viewBox")).toBe("0 0 24 24");
    expect(drawing.getAttribute("width")).toBe("16");
    expect(drawing.getAttribute("aria-hidden")).toBe("true");
    expect([...sharedRow!.querySelectorAll(".badge")].map((badge) => badge.textContent)).not.toContain("Shared");
    expect(privateRow!.querySelector(".shared-icon")).toBeNull();
    await unmount();
  });

  it("reports SKILL.md files named in another case, as a message that closes with an X", async () => {
    let misnamed = 2;
    const client = fakeClient({
      list: () => ({ skillSets: [MYFLOW] }),
      requests: { "skillset.get": () => ({ skillSet: detailOf(MYFLOW, { misnamedSkills: misnamed }), sharing: PRIVATE }) },
    });
    const { root, unmount } = setup(client);
    await settle();
    const warning = root.querySelector<HTMLElement>(".message--warning")!;
    expect(warning.textContent).toContain("2 skills are named skill.md, or SKILL.md in another case. Rename them to SKILL.md.");
    expect(warning.textContent).toContain("Skill Sets and coding agents only read SKILL.md.");
    expect(warning.textContent).not.toContain("Dismiss");
    warning.querySelector<HTMLButtonElement>(".message-close")!.click();
    expect(root.querySelector(".message--warning")).toBeNull();
    await unmount();

    misnamed = 1;
    const one = setup(client);
    await settle();
    expect(one.root.querySelector(".message--warning")?.textContent).toContain("1 skill is named skill.md, or SKILL.md in another case. Rename it to SKILL.md.");
    await one.unmount();
  });

  it("gives the main action of each view the primary style, one at a time", async () => {
    let listed: SkillSetSummary[] = [];
    const client = fakeClient({
      list: () => ({ skillSets: listed }),
      requests: { "skillset.preview": () => ({ preview: READY }) },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(buttonNamed("Add a skill set")!.classList.contains(PRIMARY)).toBe(true);
    expect(primaries(root)).toHaveLength(1);

    buttonNamed("Add a skill set")!.click();
    expect(buttonNamed("Choose folder…")!.classList.contains(PRIMARY)).toBe(true);
    expect(buttonNamed("Add skill set")!.classList.contains(PRIMARY)).toBe(false);
    expect(primaries(root)).toHaveLength(1);
    const input = root.querySelector<HTMLInputElement>(".add-panel input.cloudless-input")!;
    input.value = "/home/someone/kit";
    input.dispatchEvent(new Event("input"));
    buttonNamed("Preview")!.click();
    await settle();
    expect(buttonNamed("Add skill set")!.classList.contains(PRIMARY)).toBe(true);
    expect(buttonNamed("Choose folder…")!.classList.contains(PRIMARY)).toBe(false);
    expect(primaries(root)).toHaveLength(1);
    await unmount();

    listed = [sharedSummary];
    const sharedClient = fakeClient({
      list: () => ({ skillSets: listed }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: SHARED }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
      },
    });
    const page = setup(sharedClient);
    await settle();
    expect(page.buttonNamed("Publish…")!.classList.contains(PRIMARY)).toBe(true);
    expect(primaries(page.root)).toHaveLength(1);
    page.buttonNamed("Publish…")!.click();
    expect(page.buttonNamed("Publish")!.classList.contains(PRIMARY)).toBe(true);
    expect(page.buttonNamed("Cancel")!.classList.contains(PRIMARY)).toBe(false);
    expect(primaries(page.root)).toHaveLength(1);
    await page.unmount();
  });

  it("makes Try again the main action when an apply stopped", async () => {
    const R3 = "3".repeat(64);
    const failed: Sharing = {
      ...SHARED,
      latest: { ...LATEST, revisionId: R3, number: 3 },
      onLatest: false,
      incoming: {
        state: "failed",
        revision: { ...LATEST, revisionId: R3, number: 3 },
        summary: "",
        changesScripts: false,
        changed: 1,
        overlapping: [],
        progress: null,
        present: 0,
        total: 0,
        errorCode: "folder_changed",
        errorPath: "run.sh",
      },
    };
    const client = fakeClient({
      list: () => ({ skillSets: [{ ...sharedSummary, incoming: "failed" }] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: failed }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
      },
    });
    const { root, unmount, buttonNamed } = setup(client);
    await settle();
    expect(buttonNamed("Try again")!.classList.contains(PRIMARY)).toBe(true);
    expect(primaries(root)).toHaveLength(1);
    await unmount();
  });

  it("styles the In-app Agent checkbox with theme colors, and keeps it a labelled checkbox", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW] }) });
    const { root, unmount, openTab } = setup(client);
    await settle();
    openTab("Settings");
    const checkbox = root.querySelector<HTMLInputElement>('.switch-row input[type="checkbox"]')!;
    expect(checkbox.classList.contains("skillsets-check")).toBe(true);
    expect(checkbox.closest("label")?.textContent).toContain("In-app Agent can use this skill set");

    const at = PACKAGE_STYLES.indexOf(".skillsets-check {");
    expect(at).toBeGreaterThanOrEqual(0);
    const rules = PACKAGE_STYLES.slice(at, PACKAGE_STYLES.indexOf("/* Settings end */"));
    expect(rules).toContain("appearance: none");
    expect(rules).toContain(".skillsets-check:checked");
    expect(rules).toContain("var(--cloudless-color-accent)");
    expect(rules).toContain(".skillsets-check:focus-visible");
    expect(rules).not.toMatch(/blue|#[0-9a-f]{3,6}\b/i);
    await unmount();
  });

  it("keeps Publish at the top right only, and the sharing state in Settings", async () => {
    const client = fakeClient({
      list: () => ({ skillSets: [sharedSummary] }),
      requests: {
        "skillset.get": () => ({ skillSet: detailOf(MYFLOW), sharing: SHARED }),
        "skillset.revisions": () => ({ revisions: [], truncated: false }),
      },
    });
    const { root, unmount, openTab, panelText } = setup(client);
    await settle();
    openTab("Settings");
    expect(panelText()).toContain("Shared with the Workspace. Members keep every revision they receive.");
    const panelButtons = [...root.querySelectorAll<HTMLButtonElement>('[role="tabpanel"] button')].map((node) => node.textContent);
    expect(panelButtons).not.toContain("Publish…");
    expect(panelButtons).not.toContain("Share…");
    expect(root.querySelector(".header-actions")?.textContent).toBe("Publish…");
    await unmount();
  });
});
