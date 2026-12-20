/**
 * This Package's own CSS, adopted into the mount's shadow root and removed on unmount.
 *
 * Colors come only from the Cloudless theme tokens. Highlights use a neutral tint of the text
 * color, never a colored background; the accent color marks only borders.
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
    display: flex; flex-direction: column; gap: .1rem; width: 100%;
    padding: .5rem .45rem; border: 0; border-left: 2px solid transparent;
    background: none; color: inherit; font: inherit; text-align: left; cursor: pointer;
  }
  .list-row:hover { background: var(--skillsets-tint); }
  .list-row.is-current { border-left-color: var(--cloudless-color-accent); background: var(--skillsets-tint); }
  .list-row:focus-visible { outline: 2px solid var(--cloudless-color-focus); outline-offset: -2px; }
  .list-title { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .list-meta { color: var(--cloudless-color-text-muted); font-size: .75rem; }

  /* The main view */
  .skill-set-main { display: flex; flex-direction: column; gap: .7rem; padding: .9rem 1.2rem; min-width: 0; }
  .skill-set-header h1 { font-size: 1.15rem; }
  .skill-set-status { margin-top: .1rem; color: var(--cloudless-color-text-muted); font-size: .85rem; overflow-wrap: anywhere; }

  /* Messages: a left border marks the tone; the background stays neutral. */
  .messages { display: flex; flex-direction: column; gap: .4rem; }
  .messages:empty { display: none; }
  .message {
    display: flex; align-items: flex-start; gap: .75rem;
    padding: .55rem .5rem .55rem .75rem;
    border-left: 3px solid var(--cloudless-color-border);
    background: var(--skillsets-tint);
    font-size: .85rem;
  }
  .message--error { border-left-color: var(--cloudless-color-danger); }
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
`;
