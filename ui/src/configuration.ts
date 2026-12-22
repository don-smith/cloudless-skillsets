import { adoptPackageStyles, installPackageUiKit, type PackageMountContext, type PackageUnmount } from "@cloudless/package-ui-sdk";

import { PACKAGE_STYLES } from "./styles";
import { CONFIGURATION_TEXT } from "./text";

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className !== "") node.className = className;
  if (text !== "") node.textContent = text;
  return node;
}

/** One group: its title and a short intro on the left, its content on the right. */
function group(title: string, intro: string, ...content: HTMLElement[]): HTMLElement {
  const section = element("section", "configuration-group");
  const heading = element("h2", "configuration-group-title", title);
  heading.id = `configuration-${title.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`;
  section.setAttribute("aria-labelledby", heading.id);
  const head = element("div", "configuration-group-intro");
  head.append(heading, element("p", "cloudless-help", intro));
  const body = element("div", "configuration-group-body");
  body.append(...content);
  section.append(head, body);
  return section;
}

const paragraphs = (lines: readonly string[]): HTMLElement[] => lines.map((line) => element("p", "", line));

function bullets(lines: readonly string[]): HTMLElement {
  const list = element("ul", "configuration-points");
  list.append(...lines.map((line) => element("li", "", line)));
  return list;
}

/**
 * Mounts the Configuration page (the `settings` view): the recommended skill set layout, the
 * guidance for keeping skills self-contained, and the main guidelines for scripts. It is read-only
 * and sends no requests.
 */
export function mountConfiguration(context: PackageMountContext): PackageUnmount {
  const cleanupKit = installPackageUiKit(context.root);
  const cleanupStyles = adoptPackageStyles(context.root, PACKAGE_STYLES);
  const text = CONFIGURATION_TEXT;

  const figure = element("figure", "configuration-layout");
  const tree = element("pre");
  tree.append(element("code", "", text.layout.tree));
  figure.append(tree, element("figcaption", "cloudless-help", text.layout.caption));

  const page = element("article", "skillsets-configuration");
  page.setAttribute("aria-label", text.label);
  page.append(
    group(text.layout.title, text.layout.intro, figure, ...paragraphs(text.layout.notes)),
    group(text.selfContained.title, text.selfContained.intro, ...paragraphs(text.selfContained.body)),
    group(text.scripts.title, text.scripts.intro, bullets(text.scripts.points), element("p", "", text.scripts.more)),
    group(text.reads.title, text.reads.intro, ...paragraphs(text.reads.body)),
    group(text.outside.title, text.outside.intro, ...paragraphs(text.outside.body)),
  );
  context.root.append(page);

  let unmounted = false;
  return () => {
    if (unmounted) return;
    unmounted = true;
    page.remove();
    cleanupStyles();
    cleanupKit();
  };
}
