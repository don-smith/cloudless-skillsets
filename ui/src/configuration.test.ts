// @vitest-environment happy-dom
import { createFakePackageClient, createTestMountContext } from "@cloudless/package-ui-sdk/testing";
import { describe, expect, it } from "vitest";

import uiContract from "../../ui-contract.json";
import { mount } from "./index";

function fakeClient() {
  return createFakePackageClient({
    contract: uiContract,
    requests: {
      "skillsets.list": () => ({ skillSets: [] }),
      "skillsets.ui_state.get": () => ({ state: null }),
      "skillsets.ui_state.put": () => ({}),
    },
    subscriptions: { "skillsets.changed": () => undefined, "picker.choose": () => undefined },
  });
}

async function settle(): Promise<void> {
  for (let index = 0; index < 20; index += 1) await Promise.resolve();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

function mountView(view: "main" | "settings") {
  const client = fakeClient();
  const root = document.createElement("div").attachShadow({ mode: "open" });
  const sheetsBefore = root.adoptedStyleSheets.length;
  const unmount = mount(createTestMountContext({ root, client: client.client, displayName: "Skill Sets", view }));
  return { client, root, unmount, sheetsBefore };
}

describe("Configuration (settings view)", () => {
  it("shows the recommended skill set layout", async () => {
    const { root, unmount } = mountView("settings");
    await settle();

    const page = root.querySelector<HTMLElement>(".skillsets-configuration")!;
    expect(page).not.toBeNull();
    const headings = [...page.querySelectorAll("h2")].map((node) => node.textContent);
    expect(headings).toEqual([
      "Recommended layout",
      "Keep each skill self-contained",
      "What Skill Sets reads",
      "Bringing skills from outside Cloudless",
    ]);

    const figure = page.querySelector("figure")!;
    expect(figure.querySelector("figcaption")?.textContent).toBe("The layout coding agents expect, and the one Skill Sets reads.");
    const tree = figure.querySelector("pre")!.textContent!;
    for (const line of [
      "my-skill-set/",
      "README.md",
      "skillset.json",
      "skills/",
      "<skill>/",
      "SKILL.md",
      "scripts/",
      "references/",
      "assets/",
    ]) expect(tree).toContain(line);
    expect(tree).toContain("what the set is for, and who it's for");
    expect(tree).toContain("created for you when you add the folder");

    await unmount();
  });

  it("says skills are self-contained and why ../ paths break", async () => {
    const { root, unmount } = mountView("settings");
    await settle();
    const text = root.querySelector(".skillsets-configuration")!.textContent!;

    expect(text).toContain("refers to its own files by paths relative to its own folder");
    expect(text).toContain("Never use ../ to reach another skill or a shared folder.");
    expect(text).toContain("Coding agents load a skill by linking its folder into their own skills folder, and ../ paths break through such links.");
    expect(text).toContain("copy it into each skill that uses it, or make it a skill of its own");
    expect(text).toContain("A folder under skills/ without a SKILL.md isn't a skill.");
    expect(text).toContain(".git is always ignored.");
    expect(text).toContain("runtime.guide");

    await unmount();
  });

  it("is read-only: no requests, no controls, no panels, and unmount removes it", async () => {
    const { client, root, unmount, sheetsBefore } = mountView("settings");
    await settle();

    expect(client.calls).toEqual([]);
    expect(root.querySelector("button, input, select, textarea")).toBeNull();
    expect(root.querySelector(".cloudless-panel-side")).toBeNull();
    expect(root.querySelector(".skill-set-main")).toBeNull();
    expect(root.adoptedStyleSheets).toHaveLength(sheetsBefore + 2);

    await unmount();
    await unmount();
    expect(root.querySelector(".skillsets-configuration")).toBeNull();
    expect(root.adoptedStyleSheets).toHaveLength(sheetsBefore);
  });

  it("leaves the main view as it was", async () => {
    const { client, root, unmount } = mountView("main");
    await settle();

    expect(root.querySelector(".skillsets-configuration")).toBeNull();
    expect(root.querySelector('.cloudless-panel-side[data-panel-id="skill-sets"]')).not.toBeNull();
    expect(root.querySelector(".skill-set-main h1")?.textContent).toBe("Skill Sets");
    expect(root.querySelector(".empty-state h2")?.textContent).toBe("No skill sets yet");
    expect(client.calls.map(({ operation }) => operation).sort()).toEqual(
      ["skillsets.changed", "skillsets.list", "skillsets.ui_state.get"].sort(),
    );

    await unmount();
  });
});
