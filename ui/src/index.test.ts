// @vitest-environment happy-dom
import {
  createFakePackageClient,
  createPackageRequestError,
  createTestMountContext,
} from "@cloudless/package-ui-sdk/testing";
import uiContract from "../../ui-contract.json";
import type { PackageValue } from "@cloudless/package-ui-sdk";
import { describe, expect, it } from "vitest";

import type { PackageContract, SkillSetSummary, UiState } from "./contract.generated";
import { mount } from "./index";

const LIST = "skillsets.list";
const CHANGED = "skillsets.changed";
const UI_STATE_GET = "skillsets.ui_state.get";
const UI_STATE_PUT = "skillsets.ui_state.put";

type Requests = PackageContract["requests"];
type ListResponse = Requests[typeof LIST]["response"];
type ListHandler = (payload: PackageValue, signal?: AbortSignal) => ListResponse | Promise<ListResponse>;

const MYFLOW: SkillSetSummary = { id: "0123456789abcdef0123456789abcdef", name: "MyFlow", folder: "/home/someone/myflow" };
const DESIGN: SkillSetSummary = { id: "fedcba9876543210fedcba9876543210", name: "Design kit", folder: null };

function fakeClient(overrides: {
  list?: ListHandler;
  remembered?: UiState | null;
  saved?: UiState[];
} = {}) {
  return createFakePackageClient({
    contract: uiContract,
    requests: {
      [LIST]: overrides.list ?? (() => ({ skillSets: [] })),
      [UI_STATE_GET]: () => ({ state: overrides.remembered ?? null }),
      [UI_STATE_PUT]: (payload: PackageValue) => {
        overrides.saved?.push((payload as Requests[typeof UI_STATE_PUT]["request"]).state);
        return {};
      },
    },
    subscriptions: { [CHANGED]: () => undefined },
  });
}

function setup(client: ReturnType<typeof fakeClient>) {
  const root = document.createElement("div").attachShadow({ mode: "open" });
  const sheetsBefore = root.adoptedStyleSheets.length;
  const unmount = mount(createTestMountContext({ root, client: client.client, displayName: "Skill Sets" }));
  const panel = () => root.querySelector<HTMLElement>('.cloudless-panel-side[data-panel-id="skill-sets"]')!;
  const main = () => root.querySelector<HTMLElement>(".skill-set-main")!;
  const visible = (selector: string) => {
    const element = root.querySelector<HTMLElement>(selector);
    return element !== null && !element.hidden;
  };
  return { root, unmount, panel, main, visible, sheetsBefore };
}

async function settle(): Promise<void> {
  for (let index = 0; index < 10; index += 1) await Promise.resolve();
}

describe("Skill Sets page", () => {
  it("mounts layout A synchronously and shows the empty state when there are no skill sets", async () => {
    const client = fakeClient();
    const { root, unmount, panel, main, visible, sheetsBefore } = setup(client);

    expect(panel().querySelector("h2")?.textContent).toBe("Skill sets");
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

  it("lists skill sets, selects the first, and shows its header and the four tabs", async () => {
    const client = fakeClient({ list: () => ({ skillSets: [MYFLOW, DESIGN] }) });
    const { root, unmount, main, visible } = setup(client);
    await settle();

    const rows = [...root.querySelectorAll<HTMLButtonElement>(".list-row")];
    expect(rows.map((row) => row.querySelector(".list-title")?.textContent)).toEqual(["MyFlow", "Design kit"]);
    expect(rows[0]!.getAttribute("aria-current")).toBe("true");
    expect(main().querySelector("h1")?.textContent).toBe("MyFlow");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("/home/someone/myflow");
    expect(visible(".empty-state")).toBe(false);

    const tabs = [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
    expect(tabs.map((tab) => tab.textContent)).toEqual(["README", "Files", "Revisions", "Settings"]);
    expect(tabs[0]!.getAttribute("aria-selected")).toBe("true");

    tabs[2]!.click();
    expect(tabs[2]!.getAttribute("aria-selected")).toBe("true");
    expect(root.querySelector('[role="tabpanel"]')?.textContent).toContain("revisions");

    rows[1]!.click();
    expect(main().querySelector("h1")?.textContent).toBe("Design kit");
    expect(main().querySelector(".skill-set-status")?.textContent).toBe("Not mapped to a folder on this computer");

    await unmount();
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

  it("shows a failure as a message that closes with an X", async () => {
    const client = fakeClient({
      list: () => {
        throw createPackageRequestError({ packageError: { code: "skillsets.storage_failed", retryable: true } });
      },
    });
    const { root, unmount } = setup(client);
    await settle();

    const message = root.querySelector<HTMLElement>('.messages [role="alert"]')!;
    expect(message.textContent).toContain("skillsets.storage_failed");
    const close = message.querySelector<HTMLButtonElement>(".message-close")!;
    expect(close.getAttribute("aria-label")).toBe("Close message");
    expect(close.textContent).toBe("");
    expect(close.querySelector("svg")).not.toBeNull();

    close.click();
    expect(root.querySelector(".messages")?.childElementCount).toBe(0);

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
