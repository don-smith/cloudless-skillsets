/**
 * README and SKILL.md rendering (plan decision D3). Content can come from teammates, so raw
 * HTML is turned off, links keep only `http:`, `https:` and relative targets, and images become
 * their alternative text: the frame cannot load them anyway.
 */

import MarkdownIt from "markdown-it";

/** Whether a link target may be kept: http, https, or relative (no scheme at all). */
export function safeLink(url: string): boolean {
  const target = url.trim();
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(target);
  if (scheme === null) return !target.startsWith("//") && ![...target].some((c) => c.charCodeAt(0) < 0x20);
  const name = scheme[1]!.toLowerCase();
  return name === "http" || name === "https";
}

const markdown = new MarkdownIt({ html: false, linkify: false, typographer: false });
markdown.validateLink = safeLink;
markdown.renderer.rules.image = (tokens, index, options, env, self) => {
  const token = tokens[index]!;
  const alt = token.children === null ? token.content : self.renderInlineAsText(token.children, options, env);
  return alt === "" ? "" : `<span class="md-image">${markdown.utils.escapeHtml(alt)}</span>`;
};
const defaultLinkOpen = markdown.renderer.rules.link_open
  ?? ((tokens, index, options, _env, self) => self.renderToken(tokens, index, options));
markdown.renderer.rules.link_open = (tokens, index, options, env, self) => {
  const token = tokens[index]!;
  token.attrSet("rel", "noopener noreferrer");
  token.attrSet("target", "_blank");
  return defaultLinkOpen(tokens, index, options, env, self);
};

/** The HTML for Markdown text, safe to place with `innerHTML`. */
export function renderMarkdown(text: string): string {
  return markdown.render(text);
}
