/**
 * This Package's own CSS, adopted into the mount's shadow root and removed on unmount.
 *
 * Colors come only from the Cloudless theme tokens. Highlights use a neutral tint of the text
 * color. The accent color marks borders, the sharing icon and the checkbox's check, and fills only
 * the one primary button of a view (the UI kit's cloudless-control--primary, as in the other
 * Packages). Nothing is blue.
 */
export const PACKAGE_STYLES = `
  /* The Frame host has min-height, not a definite height; size this Package to its viewport. */
  :host {
    display: block;
    height: 100vh;
    height: 100dvh;
    color: var(--cloudless-color-text);
    background: var(--cloudless-color-background);
    font-family: var(--cloudless-font-body);
    --skillsets-tint: color-mix(in srgb, var(--cloudless-color-text) 6%, transparent);
  }
  h1, h2, p { margin: 0; }

  /* The list */
  .skill-set-list { display: flex; flex-direction: column; padding: .35rem; }
  .list-empty { padding: .5rem .45rem; }
  .list-row {
    display: flex; align-items: flex-start; justify-content: space-between; gap: .4rem; width: 100%;
    padding: .5rem .45rem; border: 0; border-left: 2px solid transparent;
    background: none; color: inherit; font: inherit; text-align: left; cursor: pointer;
  }
  .list-row:hover { background: var(--skillsets-tint); }
  .list-row.is-current { border-left-color: var(--cloudless-color-accent); background: var(--skillsets-tint); }
  .list-row:focus-visible { outline: 2px solid var(--cloudless-color-focus); outline-offset: -2px; }
  .list-main { display: flex; flex-direction: column; gap: .1rem; min-width: 0; }
  .list-title { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .list-meta { color: var(--cloudless-color-text-muted); font-size: .75rem; }

  /* The main view */
  .skill-set-main { display: flex; flex-direction: column; gap: .7rem; padding: .9rem 1.2rem; min-width: 0; }
  .skill-set-header { display: flex; align-items: flex-start; justify-content: space-between; gap: .75rem; }
  .header-text { min-width: 0; }
  .header-actions { display: flex; gap: .4rem; flex: none; }
  .header-actions:empty { display: none; }
  .skill-set-header h1 { font-size: 1.15rem; }
  .dialog-panel:empty { display: none; }
  .dialog-panel h2 { font-size: 1rem; }
  .summary-count { font-size: .75rem; justify-self: end; }
  .summary-count.is-over { color: var(--cloudless-color-danger); }
  .revision-list { list-style: none; margin: 0; padding: 0; display: grid; gap: .6rem; }
  .revision { padding: .5rem 0; border-bottom: 1px solid var(--cloudless-color-border); }
  .revision-head { display: flex; align-items: center; gap: .4rem; }
  .revision-summary { margin-top: .2rem; overflow-wrap: anywhere; }
  .revision.is-branch { margin-left: 1.6rem; padding-left: .6rem; border-left: 2px dashed var(--cloudless-color-border); opacity: .85; }
  .revision-meta { margin-top: .2rem; color: var(--cloudless-color-text-muted); font-size: .8rem; }
  .skill-set-status { margin-top: .1rem; color: var(--cloudless-color-text-muted); font-size: .85rem; overflow-wrap: anywhere; }

  /* Messages: a left border marks the tone; the background stays neutral. */
  .messages, .message-group { display: flex; flex-direction: column; gap: .4rem; }
  .message-group:empty { display: none; }
  .messages:not(:has(.message)) { display: none; }
  .message {
    display: flex; align-items: flex-start; gap: .75rem;
    padding: .55rem .5rem .55rem .75rem;
    border-left: 3px solid var(--cloudless-color-border);
    background: var(--skillsets-tint);
    font-size: .85rem;
  }
  .message--error { border-left-color: var(--cloudless-color-danger); }
  .message--warning { border-left-color: var(--cloudless-color-text-muted); }
  .message-actions { display: flex; gap: .4rem; margin-top: .45rem; }
  .message-body { flex: 1; overflow-wrap: anywhere; }
  .message-close {
    flex: none; display: inline-grid; place-items: center; width: 24px; height: 24px; padding: 0;
    border: 1px solid transparent; border-radius: 4px; background: none;
    color: var(--cloudless-color-text-muted); cursor: pointer;
  }
  .message-close:hover { border-color: var(--cloudless-color-border); color: var(--cloudless-color-text); }
  .message-close:focus-visible { outline: 2px solid var(--cloudless-color-focus); outline-offset: 1px; }

  /* Tabs */
  .tabs { display: flex; gap: .2rem; border-bottom: 1px solid var(--cloudless-color-border); }
  .tab {
    padding: .4rem .7rem; border: 0; border-bottom: 2px solid transparent; background: none;
    color: var(--cloudless-color-text-muted); font: inherit; cursor: pointer;
  }
  .tab.is-current { color: var(--cloudless-color-text); border-bottom-color: var(--cloudless-color-accent); font-weight: 600; }
  .tab:focus-visible { outline: 2px solid var(--cloudless-color-focus); outline-offset: -2px; }
  .tab-panel { padding: .3rem 0; }
  [hidden] { display: none !important; }

  /* Empty state */
  .empty-state { display: grid; gap: .4rem; max-width: 34rem; padding: 2rem 0; }
  .empty-state h2 { font-size: 1rem; }

  /* Icon buttons: never a colored background. */
  .icon-button {
    display: inline-grid; place-items: center; width: 24px; height: 24px; padding: 0;
    border: 1px solid transparent; border-radius: 4px; background: none;
    color: var(--cloudless-color-text-muted); cursor: pointer;
  }
  .icon-button:hover { border-color: var(--cloudless-color-border); color: var(--cloudless-color-text); }
  .icon-button:focus-visible { outline: 2px solid var(--cloudless-color-focus); outline-offset: 1px; }

  /* Badges and tags: outlined, on the neutral background. */
  .badges { display: inline-flex; flex-wrap: wrap; gap: .25rem; flex: none; }
  .badge {
    padding: 0 .35rem; border: 1px solid var(--cloudless-color-border);
    color: var(--cloudless-color-text-muted); font-size: .66rem; font-weight: 600;
  }
  .badge--warn { border-color: var(--cloudless-color-danger); color: var(--cloudless-color-danger); }
  /* The sharing mark, as the Exhibits Package draws it: a 16-pixel icon in the accent color. */
  .shared-icon { display: inline-flex; width: 16px; height: 16px; flex: none; color: var(--cloudless-color-accent); }
  .tag {
    display: inline-block; margin-left: .35rem; padding: 0 .3rem; border: 1px solid currentColor;
    font-size: .62rem; font-weight: 600; letter-spacing: .04em; text-transform: uppercase; white-space: nowrap;
  }
  .tag--script { color: var(--cloudless-color-accent); }
  .tag--secret { color: var(--cloudless-color-danger); cursor: help; }
  .tag--local { color: var(--cloudless-color-text); }
  .tag--incoming { color: var(--cloudless-color-text-muted); }

  /* Buttons that lose work: the danger color on the border and text only. */
  .is-danger { border-color: var(--cloudless-color-danger); color: var(--cloudless-color-danger); }
  .link-button {
    padding: 0; border: 0; background: none; color: inherit; font: inherit; cursor: pointer;
    text-decoration: underline; text-decoration-color: var(--cloudless-color-accent);
  }

  /* Review and overwrite lists */
  .review-list { list-style: none; margin: 0; padding: 0; display: grid; gap: .25rem; max-height: 18rem; overflow: auto; }
  .review-list li { padding: .2rem .3rem; border-left: 2px solid transparent; font-size: .82rem; overflow-wrap: anywhere; }
  .review-list li.is-script { border-left-color: var(--cloudless-color-accent); }
  .review-list code { font-family: var(--cloudless-font-mono); }
  .secret-line { margin-top: .15rem; color: var(--cloudless-color-danger); font-size: .78rem; }
  .filter-line { margin-bottom: .4rem; color: var(--cloudless-color-text-muted); font-size: .8rem; }

  /* README */
  .readme { line-height: 1.55; max-width: 48rem; overflow-wrap: anywhere; }
  .readme h1, .readme h2, .readme h3 { margin: 1rem 0 .4rem; }
  .readme h1 { font-size: 1.3rem; }
  .readme h2 { font-size: 1.1rem; }
  .readme h3 { font-size: 1rem; }
  .readme p, .readme ul, .readme ol, .readme pre, .readme blockquote, .readme table { margin: 0 0 .7rem; }
  .readme code { font-family: var(--cloudless-font-mono); font-size: .85em; background: var(--skillsets-tint); padding: 0 .2rem; }
  .readme pre { padding: .6rem; background: var(--skillsets-tint); overflow: auto; }
  .readme pre code { padding: 0; background: none; }
  .readme blockquote { padding-left: .8rem; border-left: 3px solid var(--cloudless-color-border); color: var(--cloudless-color-text-muted); }
  .readme a { color: inherit; text-decoration: underline; text-decoration-color: var(--cloudless-color-accent); }
  .readme table { border-collapse: collapse; }
  .readme th, .readme td { border: 1px solid var(--cloudless-color-border); padding: .2rem .4rem; }
  .md-image { color: var(--cloudless-color-text-muted); font-style: italic; }

  /* Skills: like a Configuration group, the name on the left and the description on the right.
     The two parts wrap into one column when the main view is narrow. */
  .skill-list { list-style: none; margin: 0; padding: 0; max-width: 60rem; }
  .skill-row {
    display: flex; flex-wrap: wrap; gap: .4rem 3rem;
    padding-block: 1.1rem; border-top: 1px solid var(--cloudless-color-border);
  }
  .skill-row:first-child { border-top: 0; padding-top: .5rem; }
  .skill-head { flex: 1 1 10rem; min-width: 0; display: flex; flex-direction: column; gap: .2rem; }
  .skill-body { flex: 2.2 1 18rem; min-width: 0; display: flex; flex-direction: column; gap: .3rem; overflow-wrap: anywhere; }
  .skill-name { font-weight: 600; overflow-wrap: anywhere; }
  .skill-path { color: var(--cloudless-color-text-muted); font-family: var(--cloudless-font-mono); font-size: .75rem; overflow-wrap: anywhere; }
  .skill-description { line-height: 1.5; }
  .skill-problem { color: var(--cloudless-color-danger); font-size: .85rem; }

  /* Files */
  .file-table { width: 100%; border-collapse: collapse; font-size: .82rem; }
  .file-table th {
    text-align: left; font-size: .72rem; font-weight: 600; color: var(--cloudless-color-text-muted);
    padding: .25rem .4rem; border-bottom: 1px solid var(--cloudless-color-border);
  }
  .file-table td { padding: .28rem .4rem; border-bottom: 1px solid color-mix(in srgb, var(--cloudless-color-border) 50%, transparent); }
  .file-table .path { font-family: var(--cloudless-font-mono); font-size: .8rem; word-break: break-all; }
  .file-table .size { text-align: right; color: var(--cloudless-color-text-muted); white-space: nowrap; }
  .file-table .tags { white-space: nowrap; }
  .file-table tr.is-local .path { font-weight: 600; }
  .file-table tr.is-absent .path { color: var(--cloudless-color-text-muted); text-decoration: line-through; }
  .foot { margin-top: .5rem; color: var(--cloudless-color-text-muted); font-size: .75rem; overflow-wrap: anywhere; }
  .foot code { font-family: var(--cloudless-font-mono); }
  .foot--warn { color: var(--cloudless-color-danger); }

  /* Settings */
  .switch-row { display: flex; gap: .6rem; align-items: flex-start; padding-bottom: 1rem; cursor: pointer; }
  /* A checkbox drawn with theme colors: an empty square when off, an accent check when on. */
  .skillsets-check {
    appearance: none; -webkit-appearance: none; flex: none; position: relative;
    width: 1.15rem; height: 1.15rem; margin: .1rem 0 0;
    border: 1.5px solid var(--cloudless-color-text-muted); border-radius: 3px;
    background: var(--cloudless-color-background); cursor: pointer;
  }
  .skillsets-check::before {
    content: ""; position: absolute; left: .33rem; top: .1rem; width: .3rem; height: .6rem;
    border: solid var(--cloudless-color-accent); border-width: 0 2px 2px 0;
    transform: rotate(45deg); opacity: 0;
  }
  .skillsets-check:checked { border-color: var(--cloudless-color-accent); }
  .skillsets-check:checked::before { opacity: 1; }
  .skillsets-check:hover:not(:disabled) { border-color: var(--cloudless-color-text); }
  .skillsets-check:checked:hover:not(:disabled) { border-color: var(--cloudless-color-accent); }
  .skillsets-check:focus-visible { outline: 2px solid var(--cloudless-color-focus); outline-offset: 2px; }
  .skillsets-check:disabled { opacity: .5; cursor: default; }
  /* Settings end */
  .setting-row {
    display: flex; justify-content: space-between; align-items: center; gap: 1rem;
    padding: 1rem 0; border-top: 1px solid var(--cloudless-color-border);
  }
  .setting-help, .setting-value { display: block; margin-top: .15rem; overflow-wrap: anywhere; }
  .setting-value { font-family: var(--cloudless-font-mono); font-size: .82rem; }
  .confirm { display: grid; gap: .5rem; padding: .7rem; border-left: 3px solid var(--cloudless-color-border); background: var(--skillsets-tint); }
  .confirm-actions { display: flex; gap: .4rem; }

  /* Add a skill set */
  .add-panel { display: grid; gap: .7rem; max-width: 40rem; }
  .add-panel h2 { font-size: 1rem; }
  .add-row { display: flex; gap: .5rem; align-items: flex-end; flex-wrap: wrap; }
  .add-path { flex: 1; min-width: 16rem; }
  .add-error { color: var(--cloudless-color-danger); font-size: .85rem; }
  .add-reason { flex-basis: 100%; margin: 0; }
  .add-description { resize: vertical; font: inherit; }
  .preview-hint code { font-family: var(--cloudless-font-mono); }
  .preview { display: grid; gap: .35rem; padding: .7rem; border: 1px solid var(--cloudless-color-border); }
  .preview-folder { font-family: var(--cloudless-font-mono); font-size: .8rem; overflow-wrap: anywhere; }
  .preview-name { font-weight: 600; }
  .preview-problems { margin: 0; padding-left: 1.2rem; color: var(--cloudless-color-danger); font-size: .85rem; }
  .git-warning { display: flex; gap: .4rem; align-items: flex-start; font-size: .85rem; }

  /* Configuration (the settings view): groups laid out like the Package page's About tab. */
  .skillsets-configuration { display: grid; padding: 0 0 clamp(1.25rem, 4vw, 3rem); }
  .configuration-group {
    display: grid; grid-template-columns: minmax(10rem, 1fr) minmax(0, 2.2fr); gap: 1rem 3rem;
    padding-block: 2rem; border-top: 1px solid var(--cloudless-color-border);
  }
  .configuration-group:first-child { border-top: 0; padding-top: .5rem; }
  .configuration-group-title { margin: 0 0 .35rem; font-size: 1rem; font-weight: 600; }
  .configuration-group-body { min-width: 0; max-width: 40rem; display: flex; flex-direction: column; gap: .8rem; }
  .configuration-points { margin: 0; padding-left: 1.2rem; display: grid; gap: .45rem; }
  .configuration-layout { margin: 0; display: flex; flex-direction: column; align-items: flex-start; gap: .5rem; }
  .configuration-layout pre {
    margin: 0; padding: .75rem 1rem; box-sizing: border-box;
    width: max-content; max-width: 100%; overflow-x: auto; overflow-y: hidden;
    border: 1px solid var(--cloudless-color-border); border-radius: 4px; background: var(--skillsets-tint);
    font-family: var(--cloudless-font-mono); font-size: .85rem; line-height: 1.5;
  }
  @media (max-width: 52rem) { .configuration-group { grid-template-columns: 1fr; gap: .75rem; } }
`;
