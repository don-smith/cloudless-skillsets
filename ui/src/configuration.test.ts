// @vitest-environment happy-dom
import { createFakePackageClient, createTestMountContext } from "@cloudless/package-ui-sdk/testing";
import { describe, expect, it } from "vitest";

import uiContract from "../../ui-contract.json";
import { mount } from "./index";
import { PACKAGE_STYLES } from "./styles";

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
      "Keep references inside the set",
      "Scripts",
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
    expect(tree).toContain("what the set is for");
    expect(tree).toContain("created when you add the folder");
    expect(tree).not.toContain("(name, description)");
    // Short enough for the right-hand column at normal widths.
    for (const line of tree.split("\n")) expect(line.length, line).toBeLessThanOrEqual(48);

    // The longer explanations are text below the box, not comments in the tree.
    const notes = [...figure.parentElement!.querySelectorAll(":scope > p")].map((node) => node.textContent);
    expect(notes.join(" ")).toContain("README.md says what the set is for, and who it's for.");
    expect(notes.join(" ")).toContain("skillset.json holds the set's name and description.");

    await unmount();
  });

  it("lets a skill refer to a sibling skill, and never to a folder that isn't a skill", async () => {
    const { root, unmount } = mountView("settings");
    await settle();
    const text = root.querySelector(".skillsets-configuration")!.textContent!;

    expect(text).toContain("refers to its own files by paths relative to its own folder");
    expect(text).toContain("A skill may refer to another skill in the same set as ../<skill>/…");
    expect(text).toContain("link every skill of the set under its own folder name");
    expect(text).toContain("the link name must be the folder name");
    expect(text).toContain("Never refer to a folder that isn't a skill, such as _shared/, or to anything outside the set.");
    expect(text).toContain("belong in one skill that the others refer to with ../<skill>/…");
    expect(text).not.toContain("Never use ../");
    expect(text).toContain("A folder under skills/ without a SKILL.md isn't a skill.");
    expect(text).toContain("Skill Sets reads skills only from skills/<name>/SKILL.md");
    expect(text).toContain("The name must be SKILL.md in capitals. Skill Sets tells you about a skill.md, and doesn't read it.");
    expect(text).toContain(".git is always ignored.");
    expect(text).toContain("runtime.guide");

    await unmount();
  });

  it("lists the main script guidelines in a short Scripts group, and points to the guide for the rest", async () => {
    const { root, unmount } = mountView("settings");
    await settle();

    const heading = [...root.querySelectorAll("h2")].find((node) => node.textContent === "Scripts")!;
    const group = heading.closest("section")!;
    // Heading and intro on the left, the points on the right, like every other group.
    expect(group.className).toBe("configuration-group");
    expect(group.getAttribute("aria-labelledby")).toBe(heading.id);
    expect(group.querySelector(".configuration-group-intro h2")).toBe(heading);
    expect(group.querySelector(".configuration-group-intro p")?.textContent).toBe("So scripts work on every Member's computer.");

    const body = group.querySelector(".configuration-group-body")!;
    const points = [...body.querySelectorAll("ul.configuration-points > li")].map((node) => node.textContent!);
    expect(points).toHaveLength(5);
    expect(points[0]).toContain("Need nothing installed");
    expect(points[1]).toContain("own location, not the current folder");
    expect(points[2]).toContain("Never write into the skill set");
    expect(points[3]).toContain("POSIX sh");
    expect(points[3]).toContain("Mac and Linux");
    expect(points[4]).toContain("Batch script changes");
    expect(points[4]).toContain("Everyone acknowledges");
    // Short enough to scan at the default size.
    for (const point of points) expect(point.length, point).toBeLessThanOrEqual(90);

    const pointer = body.querySelector(":scope > p")!.textContent!;
    expect(pointer).toContain("\"Scripts in a skill set\"");
    expect(pointer).toContain("runtime.guide");

    const at = PACKAGE_STYLES.indexOf(".configuration-points {");
    expect(at).toBeGreaterThanOrEqual(0);
    expect(PACKAGE_STYLES.slice(at, PACKAGE_STYLES.indexOf("}", at))).toContain("margin: 0");

    await unmount();
  });

  it("keeps the layout tree in the right-hand column, with no fixed height", async () => {
    const { root, unmount } = mountView("settings");
    await settle();

    const figure = root.querySelector("figure.configuration-layout")!;
    const group = figure.closest("section")!;
    expect(group.querySelector("h2")?.textContent).toBe("Recommended layout");
    // Heading and intro on the left, the tree on the right, like every other group.
    expect(group.className).toBe("configuration-group");
    expect(figure.parentElement?.classList.contains("configuration-group-body")).toBe(true);
    expect(group.querySelector(".configuration-group-intro h2")).not.toBeNull();
    expect(PACKAGE_STYLES).not.toContain("configuration-group--wide");

    const rule = (selector: string): string => {
      const at = PACKAGE_STYLES.indexOf(`${selector} {`);
      expect(at, selector).toBeGreaterThanOrEqual(0);
      return PACKAGE_STYLES.slice(at, PACKAGE_STYLES.indexOf("}", at));
    };
    expect(rule(".configuration-group")).toContain("grid-template-columns: minmax(10rem, 1fr) minmax(0, 2.2fr)");
    const pre = rule(".configuration-layout pre");
    expect(pre).toContain("width: max-content");
    expect(pre).toContain("max-width: 100%");
    expect(pre).toContain("overflow-x: auto");
    expect(pre).toContain("overflow-y: hidden");
    expect(pre).not.toMatch(/(^|[^-])height\s*:/);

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
