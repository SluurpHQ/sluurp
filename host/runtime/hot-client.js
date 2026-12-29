// Injected by Sluurp while serving a frontend directory.

const STATE_KEY = "sluurp.hot.state";

// The overlay's copy button: a clipboard, a tick once copied, a cross if not.
const ICON_ATTRS = 'width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"';
const CLIPBOARD = `<svg ${ICON_ATTRS}><rect width="8" height="4" x="8" y="2" rx="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/></svg>`;
const COPIED = `<svg ${ICON_ATTRS}><path d="M20 6 9 17l-5-5"/></svg>`;
const FAILED = `<svg ${ICON_ATTRS}><path d="M18 6 6 18M6 6l12 12"/></svg>`;

function swapStylesheet(path) {
  const links = [...document.querySelectorAll('link[rel="stylesheet"]')];
  const at = (l) => new URL(l.href, location.href).pathname;
  // The one served at exactly this path first: an app's `theme.css` and the
  // dashboard's `_/theme.css` both end in `theme.css`, and a change to one
  // swapped the other. Ending with it only when nothing is exactly it — an
  // app mounted under a name of its own.
  const exact = links.filter((l) => at(l) === `/${path}`);
  const same = exact.length ? exact : links.filter((l) => at(l).endsWith(`/${path}`));
  if (!same.length) return false;
  // After the last of its copies, and every other copy gone once it has painted (no unstyled flash): two swaps
  // close together each removed only the copy it cloned, and an older one left last went on winning.
  const match = same[same.length - 1];
  const fresh = match.cloneNode();
  fresh.href = `${match.href.split("?")[0]}?v=${Date.now()}`;
  // Only the copies there now: another swap's newer one, added meanwhile, stays.
  fresh.addEventListener("load", () => same.forEach((l) => l.remove()), { once: true });
  match.after(fresh);
  return true;
}

// Said to the server, which prints it: what was done with a change, how fast.
function tell(path, kind, at, why) {
  if (!at) return;
  const ms = Math.max(0, Date.now() - Number(at));
  fetch("/_sluurp/hot/report", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path, kind, ms, why }),
    keepalive: true,
  }).catch(() => {});
}

function captureState() {
  const fields = {};
  for (const el of document.querySelectorAll("input, textarea, select")) {
    const key = el.id || el.name;
    if (!key || el.type === "password") continue;
    fields[key] = el.type === "checkbox" ? el.checked : el.value;
  }
  try {
    sessionStorage.setItem(STATE_KEY, JSON.stringify({
      scrollX: window.scrollX,
      scrollY: window.scrollY,
      focus: document.activeElement?.id || null,
      fields,
    }));
  } catch { /* storage unavailable: reload without restoring */ }
}

function restoreState() {
  let saved;
  try {
    saved = JSON.parse(sessionStorage.getItem(STATE_KEY) || "null");
    sessionStorage.removeItem(STATE_KEY);
  } catch { return; }
  if (!saved) return;

  for (const [key, value] of Object.entries(saved.fields || {})) {
    const el = document.getElementById(key) || document.querySelector(`[name="${key}"]`);
    if (!el) continue;
    if (el.type === "checkbox") el.checked = value;
    else el.value = value;
    // Let frameworks that listen for input notice the restored value.
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }
  window.scrollTo(saved.scrollX || 0, saved.scrollY || 0);
  if (saved.focus) document.getElementById(saved.focus)?.focus();
}

restoreState();
// A reload that was asked for by a change: said once the page is up again.
try {
  const was = JSON.parse(sessionStorage.getItem("sluurp.hot.reloading") || "null");
  sessionStorage.removeItem("sluurp.hot.reloading");
  if (was) addEventListener("load", () => {
    tell(was.path, "reload", was.at, was.why);
    if (was.why) console.info(`[sluurp] reloaded the page, not swapped: ${was.why}`);
  }, { once: true });
} catch {}


/* ------------------------------------------------------------ the overlay

   An edit that does not parse takes the page with it: the module never runs,
   nothing renders, and the browser says so only in a console nobody has open.
   The symptom — a blank page — looks exactly like a server that died, so the
   first thing anybody does is restart it, which fixes nothing.

   So errors are shown on the page. In a shadow root with its own styles,
   because the page's stylesheet may be part of what broke, and because the
   overlay must not inherit whatever the page was in the middle of doing. */

let overlay = null;
// Whether what the overlay shows is a build error from Bun's panel (see quietBun).
let bunShows = false;
const seen = new Set();

function frame(source, line, column) {
  const lines = source.split(/\r?\n/);
  const from = Math.max(0, line - 4);
  const to = Math.min(lines.length, line + 3);
  const width = String(to).length;
  let out = "";
  for (let i = from; i < to; i++) {
    const number = String(i + 1).padStart(width, " ");
    const bad = i + 1 === line;
    out += `${bad ? "> " : "  "}${number} | ${lines[i]}\n`;
    // The caret is worth the trouble: "line 214" in a 300-line file still
    // needs looking up, and the column is the part that says which of the
    // four brackets on that line is the wrong one.
    if (bad && column > 0) {
      out += `${" ".repeat(width + 2)} | ${" ".repeat(column - 1)}^\n`;
    }
  }
  return out;
}

/* The same lines as an editor shows them: a gutter of numbers, the words
   coloured by what they are, the failing line tinted and its column marked.
   Built from text nodes only — the source is the app's, and a string in it
   must never become markup here. A small tokenizer, not a parser: enough to
   read a line at a glance, which is all a frame of seven lines is for. */
const TOKENS = /(\/\/.*$|\/\*.*?(?:\*\/|$))|("(?:[^"\\]|\\.)*"?|'(?:[^'\\]|\\.)*'?|`(?:[^`\\]|\\.)*`?)|(\b\d[\d_.]*(?:e[+-]?\d+)?n?\b)|(<\/?[A-Za-z][\w.:-]*|<\/?>|\/>)|(\b(?:const|let|var|function|return|if|else|for|while|do|switch|case|break|continue|new|typeof|instanceof|in|of|await|async|import|export|from|default|class|extends|try|catch|finally|throw|yield|interface|type|as|satisfies|void|delete)\b)|(\b(?:true|false|null|undefined|this)\b)|([A-Za-z_$][\w$]*(?=\s*\())/g;
const KINDS = ["comment", "string", "number", "tag", "keyword", "literal", "call"];

function paint(line) {
  const out = document.createDocumentFragment();
  let last = 0;
  for (const m of line.matchAll(TOKENS)) {
    if (m.index > last) out.append(line.slice(last, m.index));
    const kind = KINDS[m.slice(1).findIndex((g) => g !== undefined)];
    const span = document.createElement("span");
    span.className = `t-${kind}`;
    span.textContent = m[0];
    out.append(span);
    last = m.index + m[0].length;
  }
  if (last < line.length) out.append(line.slice(last));
  return out;
}

function editor(source, line, column) {
  const lines = source.split(/\r?\n/);
  const from = Math.max(0, line - 6);
  const to = Math.min(lines.length, line + 4);
  const view = document.createElement("div");
  view.className = "code";
  view.setAttribute("role", "region");
  view.setAttribute("aria-label", `Source around line ${line}`);
  const width = String(to).length;
  for (let i = from; i < to; i++) {
    const bad = i + 1 === line;
    const row = document.createElement("div");
    row.className = bad ? "row bad" : "row";
    const gutter = document.createElement("span");
    gutter.className = "gutter";
    gutter.textContent = String(i + 1).padStart(width, " ");
    const src = document.createElement("span");
    src.className = "src";
    src.append(paint(lines[i]));
    row.append(gutter, src);
    view.append(row);
    if (bad && column > 0) {
      const mark = document.createElement("div");
      mark.className = "row pointer";
      const g = document.createElement("span");
      g.className = "gutter";
      g.textContent = " ".repeat(width);
      const caret = document.createElement("span");
      caret.className = "src caret";
      caret.textContent = `${" ".repeat(column - 1)}^`;
      mark.append(g, caret);
      view.append(mark);
    }
  }
  return view;
}

/* A position in compiled code, back to the source it came from, by its
   source map: inline, as the dev server appends to what it compiles, or a
   file beside it, as a bundle of libraries has (/_sluurp/deps/). A bundle
   holds many files; the one the position came from is the one shown. */
async function mapBack(text, line, column, url) {
  const at = text.lastIndexOf("//# sourceMappingURL=");
  if (at < 0) return null;
  let map;
  try {
    // Up to the end of its line: anything after the map is not the map.
    const ref = text.slice(at + "//# sourceMappingURL=".length).split(/\s/)[0];
    if (ref.startsWith("data:")) {
      const bytes = Uint8Array.from(atob(ref.split("base64,")[1]), (c) => c.charCodeAt(0));
      map = JSON.parse(new TextDecoder().decode(bytes));
    } else {
      // A module a hot update made (Bun's, a `blob:` address) is no base for its map's address: the page is.
      const base = String(url).startsWith("blob:") ? location.href : new URL(url, location.href);
      const response = await fetch(new URL(ref, base));
      if (!response.ok) return null;
      map = await response.json();
    }
  } catch {
    return null;
  }
  if (!map.sourcesContent || !map.sourcesContent.length) return null;
  const digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const vlq = (segment) => {
    const out = [];
    let value = 0, shift = 0;
    for (const ch of segment) {
      const d = digits.indexOf(ch);
      value += (d & 31) << shift;
      if (d & 32) shift += 5;
      else {
        out.push(value & 1 ? -(value >> 1) : value >> 1);
        value = 0;
        shift = 0;
      }
    }
    return out;
  };
  let srcIndex = 0, srcLine = 0, srcCol = 0, best = null, last = null;
  const lines = map.mappings.split(";");
  for (let l = 0; l < lines.length && l < line; l++) {
    let genCol = 0;
    for (const seg of lines[l].split(",")) {
      if (!seg) continue;
      const v = vlq(seg);
      genCol += v[0];
      if (v.length >= 4) {
        srcIndex += v[1];
        srcLine += v[2];
        srcCol += v[3];
        // The last mapping at or before the column, on the line asked about.
        if (l === line - 1 && genCol <= column - 1) best = { index: srcIndex, line: srcLine + 1, column: srcCol + 1 };
        if (l === line - 1 && !best) best = { index: srcIndex, line: srcLine + 1, column: srcCol + 1 };
        // Remembered as it goes: a line with nothing mapped on it — a
        // comment, a line of a newer file than the one that failed — is
        // placed by the last mapping above it, not given up on.
        if (l < line - 1) last = { index: srcIndex, line: srcLine + 1, column: 1 };
      }
    }
  }
  best ??= last;
  if (!best) return null;
  const source = map.sourcesContent[best.index];
  if (!source) return null;
  // Its own name, for the heading and for opening it: what the map calls it.
  const name = map.sources && map.sources[best.index];
  return { source, name, line: best.line, column: best.column };
}

/* The error names what it is about — "hasRole is not defined", "'x' has
   already been declared" — and the file fetched here may be newer than the
   one that failed, its lines moved by the edit that fixed it. So the pointer
   goes to the nearest line that mentions that name, when one is close. */
function nearestMention(source, line, message) {
  const named = /(?:^|\s|')([A-Za-z_$][\w$]*)'? (?:is not defined|has already been declared|is not a function)/.exec(message || "");
  if (!named) return null;
  const name = named[1].replace(/\$/g, "\\$");
  const word = new RegExp("(^|[^\\w$])" + name + "(?![\\w$])");
  const lines = source.split(/\r?\n/);
  for (let d = 0; d <= 40; d++) {
    for (const at of d ? [line - 1 - d, line - 1 + d] : [line - 1]) {
      const m = at >= 0 && at < lines.length ? word.exec(lines[at]) : null;
      if (m) return { line: at + 1, column: m.index + m[1].length + 1 };
    }
  }
  return null;
}

/** Files read for their code, by address: kept while a problem is drawn, cleared for the next. */
let codeRead = {};
async function codeFrame(file, line, column, message) {
  if (!file || !line) return null;
  try {
    // Read once for every frame in it (one bundle holds them all), fresh for each problem.
    const text = await (codeRead[file] ??= fetch(file, { cache: "no-store" }).then((r) => (r.ok ? r.text() : null)));
    if (text == null) return null;
    // Compiled with its map inline: the line as it was written.
    const original = await mapBack(text, line, column || 0, file);
    if (original) {
      const at = nearestMention(original.source, original.line, message) ?? original;
      return { text: frame(original.source, at.line, at.column), source: original.source, line: at.line, column: at.column, name: original.name };
    }
    const near = nearestMention(text, line, message) ?? { line, column: column || 0 };
    return { text: frame(text, near.line, near.column), source: text, line: near.line, column: near.column };
  } catch {
    return null;
  }
}

function ensureOverlay() {
  if (overlay) return overlay;
  const host = document.createElement("div");
  host.id = "sluurp-overlay";
  host.style.cssText = "position:fixed;inset:0;z-index:2147483647";
  const root = host.attachShadow({ mode: "open" });
  root.innerHTML = `
    <style>
      /* Sluurp's Clay, light and dark. The overlay follows the system (or the choice made on it), not the page.

         It cannot ask the page: the stylesheet that carries the theme may be
         part of what broke, and a page that failed to boot never got as far
         as setting a theme attribute. The prefers-color-scheme query is the
         one signal that is always there and always right, and it is the same
         fallback the theme itself uses. Light is the default because a
         missing media query should not produce white text on white. */
      :host {
        all: initial;
        --surface: hsl(0 0% 100%);
        --sunken: hsl(50 14% 95%);
        --ink: hsl(60 2.6% 7.6%);
        --quiet: hsl(51 3.1% 40%);
        --line: hsl(30 3.3% 11.8% / 0.15);
        --bad: hsl(0 56.2% 45.4%);
        --bad-line: hsl(0 56.2% 45.4% / 0.3);
        --bad-bar: hsl(0 56.2% 45.4% / 0.08);
        --bad-tag: hsl(0 56.2% 45.4%);
        --link: hsl(215 70% 50%);
        --scrim: hsl(50 20% 99% / 0.94);
        --t-comment: #6b7280; --t-string: #047857; --t-number: #b45309;
        --t-keyword: #7c3aed; --t-tag: #be123c; --t-call: #1d4ed8;
      }
      /* Or as chosen on the panel itself (its sun and moon), kept in this browser. */
      :host([data-theme="dark"]) {
          --surface: hsl(60 2.1% 18.4%);
          --sunken: hsl(30 3.3% 11.8%);
          --ink: hsl(48 33.3% 97.1%);
          --quiet: hsl(48 4.8% 59.2%);
          --line: hsl(51 16.5% 84.5% / 0.15);
          --bad: hsl(0 67% 59.6%);
          --bad-line: hsl(0 67% 59.6% / 0.35);
          --bad-bar: hsl(0 67% 59.6% / 0.12);
          --bad-tag: hsl(0 67% 59.6%);
          --link: hsl(215 80% 64%);
          --scrim: hsl(60 2.7% 14.5% / 0.94);
          --t-comment: #9ca3af; --t-string: #6ee7b7; --t-number: #fcd34d;
          --t-keyword: #c4b5fd; --t-tag: #fda4af; --t-call: #93c5fd;
        }
      @media (prefers-color-scheme: dark) {
        :host(:not([data-theme="light"])) {
          --surface: hsl(60 2.1% 18.4%);
          --sunken: hsl(30 3.3% 11.8%);
          --ink: hsl(48 33.3% 97.1%);
          --quiet: hsl(48 4.8% 59.2%);
          --line: hsl(51 16.5% 84.5% / 0.15);
          --bad: hsl(0 67% 59.6%);
          --bad-line: hsl(0 67% 59.6% / 0.35);
          --bad-bar: hsl(0 67% 59.6% / 0.12);
          --bad-tag: hsl(0 67% 59.6%);
          --link: hsl(215 80% 64%);
          --scrim: hsl(60 2.7% 14.5% / 0.94);
          --t-comment: #9ca3af; --t-string: #6ee7b7; --t-number: #fcd34d;
          --t-keyword: #c4b5fd; --t-tag: #fda4af; --t-call: #93c5fd;
        }
      }
      .sheet {
        position: fixed; inset: 0; overflow: auto;
        background: var(--scrim);
        font: 14px/1.55 Inter, ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif;
        color: var(--ink); padding: 48px 24px;
      }
      .card {
        max-width: 900px; margin: 0 auto;
        border: 1px solid var(--line); border-radius: 14px;
        background: var(--surface); overflow: hidden;
        box-shadow: 0 1px 2px rgba(0,0,0,.04), 0 12px 32px -12px rgba(0,0,0,.18);
      }
      .bar {
        display: flex; align-items: center; gap: 12px;
        padding: 14px 16px; border-bottom: 1px solid var(--line);
      }
      .mark {
        display: grid; place-items: center; width: 32px; height: 32px; flex: none;
        border-radius: 9px; background: var(--bad-bar); color: var(--bad-tag);
        border: 1px solid var(--bad-line);
      }
      .title { display: grid; line-height: 1.3 }
      .title b { font-weight: 600 }
      .title small { color: var(--quiet); font-size: 12px }
      .count {
        margin-left: auto; font-size: 12px; color: var(--bad-tag);
        background: var(--bad-bar); border-radius: 999px; padding: 1px 8px;
      }
      .close {
        all: unset; cursor: pointer; color: var(--quiet); border-radius: 6px;
        display: grid; place-items: center; width: 28px; height: 28px;
      }
      .close:hover { background: var(--sunken) }
      .close:hover { color: var(--ink) }
      .copy {
        all: unset; cursor: pointer; color: var(--quiet); border-radius: 6px;
        display: grid; place-items: center; width: 28px; height: 28px;
      }
      .copy:hover { background: var(--sunken) }
      .copy:hover { color: var(--ink) }
      .theme { all: unset; cursor: pointer; color: var(--quiet); border-radius: 6px; display: grid; place-items: center; width: 28px; height: 28px }
      .theme:hover { background: var(--sunken); color: var(--ink) }
      .item { padding: 16px; border-top: 1px solid var(--line) }
      .item:first-of-type { border-top: 0 }
      .message { color: var(--bad); white-space: pre-wrap; margin: 0 0 6px; font: 500 13px/1.6 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace }
      .where { color: var(--quiet); font: 12px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; margin: 0 0 12px }
      .where a { color: var(--link); text-decoration: none }
      .where a:hover { text-decoration: underline }
      pre {
        margin: 0; padding: 12px; overflow-x: auto;
        background: var(--sunken); border: 1px solid var(--line); border-radius: 6px;
        color: var(--ink); white-space: pre; tab-size: 2;
        font: 12.5px/1.6 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      }
      /* The code, as an editor shows it. */
      .code {
        overflow-x: auto; padding: 8px 0;
        background: var(--sunken); border: 1px solid var(--line); border-radius: 6px;
        color: var(--ink); tab-size: 2;
        font: 12.5px/1.65 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      }
      .row { display: flex; min-width: max-content; white-space: pre }
      .row.bad { background: var(--bad-bar); box-shadow: inset 2px 0 0 var(--bad) }
      .gutter {
        position: sticky; left: 0; flex: none; padding: 0 12px 0 14px; margin-right: 12px;
        color: var(--quiet); background: var(--sunken); border-right: 1px solid var(--line);
        text-align: right; user-select: none;
      }
      .row.bad .gutter { color: var(--bad); font-weight: 600; background: var(--bad-bar) }
      .src { padding-right: 16px }
      .caret { color: var(--bad); font-weight: 700 }
      .t-comment { color: var(--t-comment); font-style: italic }
      .t-string { color: var(--t-string) }
      .t-number, .t-literal { color: var(--t-number) }
      .t-keyword { color: var(--t-keyword) }
      .t-tag { color: var(--t-tag) }
      .t-call { color: var(--t-call) }
      .stack { margin-top: 10px; font: 12px/1.6 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace }
      .stack summary { cursor: default; color: var(--quiet); user-select: none; padding: 2px 0 }
      .stack summary:hover { color: var(--ink) }
      .frame { display: flex; gap: 12px; justify-content: space-between; padding: 3px 8px; border-radius: 4px; color: var(--ink); text-decoration: none }
      .frame:hover { background: var(--sunken) }
      .frame.dim { color: var(--quiet) }
      .frame .fn { overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
      .frame .at { flex: none; color: var(--quiet) }
      .hint { padding: 10px 16px; border-top: 1px solid var(--line); background: var(--sunken); color: var(--quiet); font-size: 12px }
      .title { min-width: 0 }
      .title b, .title small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
      .count { white-space: nowrap; flex: none }
      /* A phone: the card from edge to edge below the notch, the title on one
         line, the count whole, buttons a finger can hit, and code that wraps
         rather than scrolling sideways under a thumb. */
      @media (max-width: 639px) {
        .sheet { padding: max(12px, env(safe-area-inset-top)) 12px max(12px, env(safe-area-inset-bottom)) }
        .card { border-radius: 12px }
        .bar { gap: 8px; padding: 10px 8px 10px 12px }
        .title b { font-size: 14px; white-space: normal; line-height: 1.25 }
        .copy, .close, .theme { width: 44px; height: 44px }
        .item { padding: 12px }
        .message { word-break: break-word }
        pre { white-space: pre-wrap; word-break: break-word; font-size: 12px; padding: 10px }
      }
    </style>
    <div class="sheet" part="sheet">
      <div class="card">
        <div class="bar">
          <span class="mark" aria-hidden="true"><svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/></svg></span>
          <span class="title"><b>Something on this page failed</b><small>Sluurp dev server</small></span>
          <span class="count"></span>
          <button class="theme" aria-label="Light or dark"></button>
          <button class="copy" aria-label="Copy every problem, with where it happened">${CLIPBOARD}</button>
          <button class="close" aria-label="Dismiss (Esc)"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12"/></svg></button>
        </div>
        <div class="items"></div>
        <div class="hint">Fix the file and save &mdash; this clears itself on the next reload.</div>
      </div>
    </div>`;
  root.querySelector(".close").addEventListener("click", dismiss);
  // Light or dark for the panel alone, whatever the page or the computer is: kept in this browser.
  const THEME_KEY = "sluurp.overlay.theme";
  const themeButton = root.querySelector(".theme");
  const SUN = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></svg>';
  const MOON = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>';
  const darkNow = () => host.dataset.theme ? host.dataset.theme === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
  const showTheme = () => {
    themeButton.innerHTML = darkNow() ? SUN : MOON;
    themeButton.setAttribute("aria-label", darkNow() ? "Light" : "Dark");
  };
  try {
    const kept = localStorage.getItem(THEME_KEY);
    if (kept === "light" || kept === "dark") host.dataset.theme = kept;
  } catch {}
  showTheme();
  themeButton.addEventListener("click", () => {
    host.dataset.theme = darkNow() ? "light" : "dark";
    try { localStorage.setItem(THEME_KEY, host.dataset.theme); } catch {}
    showTheme();
  });
  // Everything shown, as text: what is pasted into an issue, a chat or an
  // assistant, rather than retyped from a screenshot.
  const copy = root.querySelector(".copy");
  copy.addEventListener("click", async () => {
    // Each as it reads in a terminal (`copy`): the laid-out code, copied as
    // the page draws it, put every line number on a line of its own.
    const text = [...root.querySelectorAll(".item")]
      .map((item) => item.copy ?? item.innerText.trim())
      .join("\n\n---\n\n");
    try {
      await navigator.clipboard.writeText(`${text}\n\n${location.href}`);
      copy.innerHTML = COPIED;
    } catch {
      copy.innerHTML = FAILED;
    }
    setTimeout(() => (copy.innerHTML = CLIPBOARD), 1500);
  });
  // Its styles as a constructed stylesheet, not a `<style>`: a page with a
  // Content-Security-Policy refuses a `<style>` without its nonce, and this
  // one was written by `innerHTML`, which no nonce reaches.
  for (const style of root.querySelectorAll("style")) {
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(style.textContent);
      root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
      style.remove();
    } catch { /* an older browser: the <style> stays */ }
  }
  document.documentElement.append(host);
  overlay = { host, root };
  return overlay;
}

function dismiss() {
  overlay?.host.remove();
  overlay = null;
  bunShows = false;
  seen.clear();
}

addEventListener("keydown", (e) => {
  if (e.key === "Escape" && overlay) dismiss();
});

// What ran on the server rather than in this page.
const SERVER_SIDE = new Set(["page", "function", "hook", "job", "agent"]);

/** A file of the app on disk, from the URL it is served at: for the editor. */
function diskPath(file) {
  try {
    const path = new URL(file, location.href).pathname.replace(/^\/_sluurp\/source/, "");
    const prefix = Object.keys(ROOTS).sort((a, b) => b.length - a.length).find((p) => p === "" || path.startsWith(p + "/"));
    return prefix === undefined ? null : ROOTS[prefix] + path.slice(prefix.length);
  } catch {
    return null;
  }
}

// A stack's frames: `at fn (file:line:col)`, or `at file:line:col`.
// No commercial plugin lock in open-source Sluurp.
const LOCKED = /$^/;
const FRAME = /^\s*at\s+(?:(.*?)\s+\()?((?:https?|blob):[^\s()]+?):(\d+):(\d+)\)?\s*$/;
// Frames of the test library or Sluurp's own runtime: not where the problem is.
const MACHINERY = /\/sluurp-test\.js|\/sluurp-primitives\.js|\/_sluurp\/|\/sluurp-reactive\.js|\/node_modules\//;

/** A value quoted in a message cut to its ends when long: the words around it stay readable. */
const shorten = (text) => text.replace(/"((?:[^"\\]|\\.){160,})"/g, (_, v) => `"${v.slice(0, 60)} … ${v.slice(-60)}"`);

/**
 * A page Bun serves (a React app) has Bun's error overlay too: it is kept out of sight, and what only it hears
 * of (a module that will not build) is shown in this one, so there is one panel, this one.
 */
// Any page may have it: Bun's "Build Failed" page, served when the first load does not build, has no script of Bun's.
const quietBun = () => {
  const hide = document.createElement("style");
  hide.textContent = "bun-hmr { display: none !important }";
  document.head.append(hide);
  // As Bun's panel is: its errors shown here while it shows them, and taken away when it clears them.
  const read = (shadow) => {
    const shown = shadow.host.style.display !== "none";
    const blocks = shown ? [...shadow.querySelectorAll(".error-content > *:not(.r-error)")] : [];
    if (!blocks.length) {
      if (bunShows) (bunShows = false, dismiss());
      return;
    }
    for (const block of blocks) {
      const message = block.querySelector(".message, .message-desc")?.textContent?.trim();
      const link = block.querySelector(".file-name, a")?.textContent?.trim();
      const line = Number(block.querySelector(".gutter > div")?.textContent) || 0;
      if (message) (bunShows = true, report(message.replace(/^error:\s*/, ""), link || "", line, 0, "build"));
    }
  };
  // What it shows already (drawn before this ran), then what it shows next.
  const watch = (shadow) => {
    read(shadow);
    new MutationObserver(() => read(shadow)).observe(shadow, { childList: true, subtree: true, characterData: true });
    new MutationObserver(() => read(shadow)).observe(shadow.host, { attributes: true, attributeFilter: ["style"] });
  };
  const found = () => document.querySelector("bun-hmr")?.shadowRoot;
  if (found()) watch(found());
  else new MutationObserver((_, o) => { if (found()) { o.disconnect(); watch(found()); } }).observe(document.documentElement, { childList: true, subtree: true });
};
if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", quietBun, { once: true });
else quietBun();

async function report(message, file, line, column, origin = "browser", path = null) {
  codeRead = {};
  // A stack given as the message: the words apart, the frames listed, the code shown at the first of the app's own.
  let frames = [];
  const cut = message.search(/\n\s+at\s/);
  if (cut > 0) {
    frames = message.slice(cut + 1).split("\n").map((l) => FRAME.exec(l)).filter(Boolean)
      .map(([, fn, url, ln, col]) => ({ fn: fn || "", url, line: Number(ln), column: Number(col), own: !MACHINERY.test(url) }));
    message = message.slice(0, cut).trim();
    const first = frames.find((f) => f.own) ?? frames[0];
    // Thrown in a library (a hook told how it was called wrong): the place is where the page called it.
    if (first && (!file || (MACHINERY.test(file) && first.own))) ({ url: file, line, column } = first);
  }
  // The same broken import fails once per importer, so the same message from
  // the same place is shown once. Five copies of one syntax error is five
  // times the work to see that it is one syntax error.
  // A blob's address is new each time it is made — every chart's worker is
  // one — so the same code run twelve times is one place, not twelve.
  const place = String(file ?? "").startsWith("blob:") ? "blob" : file;
  const key = `${message}@${place}:${line}:${column}`;
  if (seen.has(key)) return;
  seen.add(key);

  const { root } = ensureOverlay();
  const item = document.createElement("div");
  item.className = "item";

  item.dataset.side = SERVER_SIDE.has(origin) ? "server" : "browser";
  if (LOCKED.test(message)) item.dataset.locked = "";
  const said = document.createElement("p");
  said.className = "message";
  said.textContent = shorten(message);
  item.append(said);

  if (file) {
    const where = document.createElement("p");
    where.className = "where";
    const link = document.createElement("a");
    const shown = file.replace(location.origin, "").replace(/^\/_sluurp\/source/, "");
    link.href = file;
    link.textContent = line ? `${shown}:${line}:${column || 0}` : shown;
    link.dataset.shown = shown;
    where.append(link);
    const disk = path ?? diskPath(file);
    if (disk) {
      const open = document.createElement("a");
      open.className = "open";
      open.href = `vscode://file/${disk}:${line || 1}:${column || 1}`;
      open.textContent = "Open in editor";
      where.append(" \u00b7 ", open);
    }
    item.append(where);
  }

  root.querySelector(".items").append(item);
  root.querySelector(".count").textContent = `${seen.size} problem${seen.size > 1 ? "s" : ""}`;
  // Only paid plugins this server has not bought: nothing in the code to fix.
  const items = [...root.querySelectorAll(".item")];
  root.querySelector(".hint").textContent = items.every((i) => "locked" in i.dataset)
    ? "Nothing to fix in the code: get the plugin for this server in the admin's Marketplace, then reload."
    : "Fix the file and save — this clears itself on the next reload.";
  // Where they happened, under the title: the browser, the server, or both.
  const sides = new Set([...root.querySelectorAll(".item")].map((i) => i.dataset.side));
  root.querySelector(".title small").textContent = sides.size > 1 ? "Browser and server" : sides.has("server") ? "Server" : "Browser";

  let code = await codeFrame(file, line, column, message);
  // A library's own line (mapped into node_modules, or a component copied in from shadcn under components/ui): the first frame, of the error's or of the components React was
  // drawing, whose source is the app's own, shown instead. One bundle holds both, so only the map tells them apart.
  const borrowed = (name) => /node_modules|components\/ui\//.test(name);
  if (code?.name && borrowed(code.name)) {
    for (const f of frames.slice(0, 40)) {
      const mapped = await codeFrame(f.url, f.line, f.column, message);
      if (mapped?.name && !borrowed(mapped.name)) {
        ({ url: file, line, column } = f);
        code = mapped;
        break;
      }
    }
  }
  if (code) {
    // The place as it was written, now that the map has said where that is.
    // A library's bundle names the library's own file: that is where it is.
    const link = item.querySelector(".where a");
    const named = code.name && !/^(\.\.\/)*$/.test(code.name) ? code.name.replace(/^(\.\.\/)+/, "") : null;
    if (link) link.textContent = `${named ?? link.dataset.shown}:${code.line}:${code.column}`;
    let open = item.querySelector(".where a.open");
    // Named by its place on disk (the server names it so when it knows): opened there.
    const disk = named && /^([A-Za-z]:)?\//.test(named) ? named : null;
    if (!open && disk && link) {
      open = document.createElement("a");
      open.className = "open";
      open.textContent = "Open in editor";
      link.parentElement.append(" · ", open);
    }
    if (open) open.href = disk ? `vscode://file/${disk}:${code.line}:${code.column}` : open.href.replace(/:\d+:\d+$/, `:${code.line}:${code.column}`);
    item.append(editor(code.source, code.line, code.column));
  }
  if (frames.length) item.append(stackList(frames));
  // What Copy takes: the message, where, and the lines as a terminal shows
  // them — `> 63 | code`, a caret under the column.
  const where = item.querySelector(".where a")?.textContent;
  // And the stack, one frame a line, for whoever is asked to look at it.
  const stackText = frames.map((f) => `  at ${f.fn || "<anonymous>"} (${f.url}:${f.line}:${f.column})`).join("\n");
  item.copy = [message, where, code?.text?.replace(/\n$/, ""), stackText].filter(Boolean).join("\n\n");
}

/** The frames under the code, folded: each a function and where, the app's own in full ink. */
function stackList(frames) {
  const box = document.createElement("details");
  box.className = "stack";
  const head = document.createElement("summary");
  head.textContent = `Stack · ${frames.length} frame${frames.length > 1 ? "s" : ""}`;
  box.append(head);
  for (const f of frames) {
    const row = document.createElement("a");
    row.className = f.own ? "frame" : "frame dim";
    row.href = f.url;
    row.target = "_blank";
    const name = document.createElement("span");
    name.className = "fn";
    name.textContent = f.fn || "(anonymous)";
    const at = document.createElement("span");
    at.className = "at";
    at.textContent = `${f.url.replace(location.origin, "").replace(/\?.*$/, "")}:${f.line}`;
    row.append(name, at);
    box.append(row);
  }
  return box;
}

// Three ways a broken edit arrives, and all three have to be caught.
//
// A syntax error in a module is an `error` event on the window with a file
// and a line. A module that throws while evaluating is the same. A failed
// *load* — a renamed file, a bad path — does not reach `onerror` at all: it
// is an `error` event on the element, which does not bubble, so it is only
// visible to a capturing listener.
addEventListener("error", (e) => {
  if (e.target && e.target !== window && e.target.tagName) {
    // One taken off the page while it loaded (a stylesheet swapped for its next version) failed nothing.
    if (!e.target.isConnected) return;
    const src = e.target.src || e.target.href;
    if (!src) return;
    const failed = () => report(`Failed to load ${new URL(src, location.href).pathname}`, src, 0, 0);
    // A stylesheet's error comes without the reason, and sometimes when it loaded (a frame restyled while it
    // loaded): asked for again, it is said only when it really is not there.
    if (e.target.tagName === "LINK") fetch(src, { method: "HEAD", cache: "no-store" }).then((r) => r.ok || failed(), failed);
    else failed();
    return;
  }
  // Not a failure: the browser saying it will deliver some resize
  // notifications on the next frame instead of this one. Nothing is lost,
  // and a panel saying "something on this page failed" over it is wrong.
  if (/^ResizeObserver loop/.test(e.message || "")) return;
  // With its stack when it has one: the place is then the first frame that is the page's own (not a library's,
  // where it was thrown), and the frames are listed under the code.
  const stack = String(e.error?.stack ?? "");
  const frames = stack.indexOf("\n    at ");
  report((e.message || String(e.error)) + (frames > 0 ? stack.slice(frames) : ""), e.filename, e.lineno, e.colno, e.error?.sluurpOrigin || "browser");
}, true);

/* ------------------------------------------------------------ the counter

   What went wrong without breaking the page — a promise nobody caught, a
   request the server refused, a server function, hook, job or agent that
   failed, a console.error — is not worth covering the page for. It is
   counted in a corner instead, and a click opens it all in the overlay,
   the same list the page's fatal errors are shown in. */

const quiet = [];
let counter = null;

function note(message, file = "", line = 0, column = 0, origin = "browser", path = null) {
  // Under Bun the console has said it; no counter of our own.
  if (document.querySelector('script[src*="/_bun/"]')) return;
  const key = `${origin}:${message}@${file}:${line}`;
  if (quiet.some((q) => q.key === key)) return;
  quiet.push({ key, message, file, line, column, origin, path });
  if (!counter) {
    const host = document.createElement("div");
    host.style.cssText = "position:fixed;right:12px;bottom:12px;z-index:2147483646";
    const root = host.attachShadow({ mode: "open" });
    root.innerHTML = `<button aria-label="Problems while developing: show them" style="all:unset;cursor:pointer;display:flex;align-items:center;gap:6px;padding:6px 11px;border-radius:999px;background:#fff7ed;color:#9a3412;border:1px solid #fdba74;box-shadow:0 2px 8px rgb(0 0 0/.12);font:600 12px/16px system-ui,sans-serif"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 9v4M12 17h.01M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/></svg><span></span></button>`;
    root.querySelector("button").addEventListener("click", () => {
      for (const q of quiet.splice(0)) report(q.message, q.file, q.line, q.column, q.origin, q.path);
      counter.host.remove();
      counter = null;
    });
    document.documentElement.append(host);
    counter = { host, count: root.querySelector("span") };
  }
  counter.count.textContent = `${quiet.length} problem${quiet.length > 1 ? "s" : ""}`;
}

// The Tests screen shows a test's failure with its code: the line as written, from its map.
globalThis.__sluurpCodeFrame = codeFrame;
// What a page caught itself (a React error boundary: never an `error` event), shown here all the same. The frame is
// the first of the stack that is the page's own, not React's.
// And taken away once it draws again: the code fixed, a hot update has drawn it without the error.
globalThis.__sluurpReportCleared = () => dismiss();
// With React's component stack when the root gives it (createRoot's onUncaughtError / onCaughtError): the components
// it was drawing, with where each is written, so a library's error (a menu's label outside its group) still names
// the page's own component.
globalThis.__sluurpReport = (error, componentStack) => {
  const stack = String(error?.stack ?? "");
  const frames = stack.indexOf("\n    at ");
  const components = String(componentStack ?? "").split("\n").map((l) => l.trim()).filter((l) => l.startsWith("at ")).map((l) => `    ${l}`).join("\n");
  report((error?.message ?? String(error)) + (frames > 0 ? stack.slice(frames) : "") + (components ? `\n${components}` : ""), "", 0, 0, "browser");
};
const fromTest = (stack) => /\.test\.(tsx?|jsx?)\b/.test(String(stack ?? ""));
addEventListener("unhandledrejection", (e) => {
  const reason = e.reason;
  if (fromTest(reason?.stack)) return;
  note(
    reason?.stack ? String(reason.stack) : `Unhandled rejection: ${reason?.message ?? String(reason)}`,
    reason?.fileName || "",
    reason?.lineNumber || 0,
    reason?.columnNumber || 0,
  );
});

// A console.error is somebody saying something failed.
const consoleError = console.error.bind(console);
console.error = (...args) => {
  consoleError(...args);
  const text = args.map((a) => (a instanceof Error ? a.stack || a.message : typeof a === "string" ? a : (() => { try { return JSON.stringify(a); } catch { return String(a); } })())).join(" ");
  if (!text.startsWith("[sluurp] hot")) note(text, "", 0, 0, "console");
};

// A request the API refused, or failed on: what was asked, and what it said.
// Not a sign-in refused: a wrong password is somebody's typo, which the app
// already answers on screen, not a fault in the code.
const answered = (url, status) => status < 500 && /\/auth-(with|refresh|methods)|\/request-(password|otp|verification)/.test(url.pathname);
const fetched = window.fetch.bind(window);
/**
 * The app's own files a call came from, off its stack: which code asked for a read, so Hawkeye's
 * Graph joins data to the components that code draws rather than to any showing the same words.
 */
globalThis.__sluurpAskedBy = () => {
  const out = [];
  for (const m of String(new Error().stack ?? "").matchAll(/(https?:\/\/[^\s)]+?):\d+:\d+/g)) {
    try {
      const u = new URL(m[1]);
      if (u.origin !== location.origin || /^\/(_|kit\/|vendor\/|sluurp)/.test(u.pathname)) continue;
      const file = u.pathname.slice(1);
      if (/\.(tsx?|jsx?)$/.test(file) && !out.includes(file)) out.push(file);
    } catch { /* not a place in a file */ }
  }
  return out;
};
window.fetch = async (input, init) => {
  const asked = globalThis.__sluurpAskedBy();
  const response = await fetched(input, init);
  try {
    const url = new URL(typeof input === "string" || input instanceof URL ? input : input.url, location.href);
    // Not found, not allowed, already there: answers an app expects and
    // shows, not faults. What is reported is a request the code got wrong
    // (400, 422) or the server failing (5xx). And not one sent by hand from
    // the admin's API screen, whose answer is the point of sending it.
    const expected = [401, 403, 404, 409].includes(response.status);
    // A test's own request: a refusal it asks for is what it checks.
    const byHand = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined)).has("x-sluurp-try")
      || asked.some((file) => /\.test\.(tsx?|jsx?)$/.test(file));
    if (response.status >= 400 && !expected && !byHand && url.origin === location.origin && url.pathname.startsWith("/api/") && !answered(url, response.status)) {
      const method = (init?.method || (input instanceof Request ? input.method : "GET")).toUpperCase();
      const body = await response.clone().json().catch(() => null);
      note(`${method} ${url.pathname}${url.search} \u2192 ${response.status}${body?.message ? `: ${body.message}` : ""}`, "", 0, 0, "request");
    }
  } catch { /* a request it cannot read is not one to report */ }
  // What the page read from the API, as it came: Hawkeye shows it beside the part that uses it.
  try {
    const url = new URL(typeof input === "string" || input instanceof URL ? input : input.url, location.href);
    const method = (init?.method || (input instanceof Request ? input.method : "GET")).toUpperCase();
    // Any JSON the page's own server answered, a server function's (a POST) as much as a read, not a sign-in's.
    const kept = response.ok && url.origin === location.origin && !/\/auth-|\/_sluurp\//.test(url.pathname);
    if (kept && /json/.test(response.headers.get("content-type") ?? "")) {
      response.clone().json().then((data) => {
        const read = (window.__sluurpData ??= []);
        read.push({ url: (method === "GET" ? "" : `${method} `) + url.pathname + url.search, data, at: Date.now(), from: asked });
        if (read.length > 40) read.shift();
      }, () => {});
    }
  } catch { /* not one to keep */ }
  return response;
};

let source;
let handling = Promise.resolve();
// The page at the top holds the one connection; a page framed in it (the Storyboard's, Hawkeye's frames) hears
// its changes from it, on a channel named for that page: frames each holding one used up the browser's six per
// server, and their pages' own requests waited for ever.
const hotTop = (() => { try { return window.top !== window && window.top.location.origin === location.origin ? window.top : null; } catch { return null; } })();
const HOT_EVENTS = ["changed", "library", "problem"];
function connect() {
  if (hotTop?.__sluurpHot) {
    source = new EventTarget();
    new BroadcastChannel(hotTop.__sluurpHot).onmessage = (m) => source.dispatchEvent(new MessageEvent(m.data.type, { data: m.data.data, lastEventId: m.data.id }));
  } else {
    source = new EventSource("/_sluurp/hot");
    window.__sluurpHot ??= "sluurp-hot:" + Math.random().toString(36).slice(2);
    const channel = new BroadcastChannel(window.__sluurpHot);
    for (const type of HOT_EVENTS) source.addEventListener(type, (e) => channel.postMessage({ type, data: e.data, id: e.lastEventId }));
  }
  // One change at a time, in the order they came: a fix saved while the
  // broken version was still loading ran beside it, the two sharing what a
  // swap is in the middle of, and the fix was lost.
  source.addEventListener("changed", (e) => {
    // Claimed by the page, at once and not behind other changes: something on it
    // deals with this file itself (the Tests screen runs a changed test again),
    // so nothing is swapped or reloaded.
    const raw = e.data || "*";
    const path = raw.startsWith("-") ? raw.slice(1) : raw;
    if (!dispatchEvent(new CustomEvent("sluurp:changed", { detail: { path, gone: raw.startsWith("-") }, cancelable: true }))) {
      tell(path, "swap", (e.lastEventId || "").split(":")[0]);
      return;
    }
    handling = handling.then(() => changed(e)).catch((error) => console.debug("[sluurp] hot:", error));
  });
  // A kit file an app bundles changed: said to the page (the Storyboard reads it again), nothing done here.
  source.addEventListener("library", (e) => dispatchEvent(new CustomEvent("sluurp:library", { detail: { path: e.data || "" } })));
  // What went wrong on the server: a function, a hook, a job, an agent.
  source.addEventListener("problem", (e) => {
    try {
      const p = JSON.parse(e.data);
      const file = p.file ? `/_sluurp/source${p.file}` : "";
      if (p.fatal) report(p.message, file, p.line, p.column, p.origin, p.path);
      else note(p.message, file, p.line, p.column, p.origin, p.path);
    } catch { /* not one this page can read */ }
  });
  // A page rendered on the server, re-rendered where it is: its body fetched and
  // put in place of the old one, rather than the whole page reloaded (a flash,
  // the scroll lost). Its islands hydrate again by themselves (custom elements).
  // Attributes an island's runtime or the dev tools put on it, not what the server said.
  const OWN = new Set(["data-src", "data-hydrated", "data-drawn", "data-island-error", "style"]);
  const said = (el) => [...el.attributes].filter((a) => !OWN.has(a.name)).map((a) => `${a.name}=${a.value}`).sort().join("\n");
  // A React client component too (<sluurp-react>): kept while its component and props are the same.
  const island = (n) => n.nodeType === 1 && (n.localName === "sluurp-island" || n.localName === "sluurp-react");
  const alike = (a, b) => a.nodeType === b.nodeType && (a.nodeType !== 1 || (a.localName === b.localName && (!island(a) || said(a) === said(b))));
  // Whether anything in `from` was changed to match `to`.
  function morph(from, to, decorators) {
    let changed = false;
    if (island(from)) {
      for (const name of ["data-src"]) to.hasAttribute(name) ? from.setAttribute(name, to.getAttribute(name)) : from.removeAttribute(name);
      // What React drew is React's: never morphed under it.
      if (from.hasAttribute("data-drawn") || from.localName === "sluurp-react") return false;
    } else {
      for (const a of [...from.attributes]) if (!to.hasAttribute(a.name)) (from.removeAttribute(a.name), (changed = true));
      for (const a of to.attributes) if (from.getAttribute(a.name) !== a.value) (from.setAttribute(a.name, a.value), (changed = true));
    }
    // A frame's document is its own: left alone.
    if (from.localName === "iframe") return changed;
    // Already as it should be: nothing under it touched.
    if (from.isEqualNode(to)) return changed;
    const olds = [...from.childNodes];
    let at = 0;
    for (const nu of [...to.childNodes]) {
      let old = olds[at];
      if (!old || !alike(old, nu)) {
        // Further on, perhaps (something was added before it): moved into place, not recreated.
        const later = olds.findIndex((o, i) => i > at && alike(o, nu) && (island(o) || o.isEqualNode(nu)));
        if (later > 0) {
          old = olds.splice(later, 1)[0];
          from.insertBefore(old, olds[at] ?? null);
          olds.splice(at, 0, old);
        } else {
          const made = document.importNode(nu, true);
          from.insertBefore(made, olds[at] ?? null);
          olds.splice(at, 0, made);
          at++;
          changed = true;
          continue;
        }
        changed = true;
      }
      if (old.nodeType === 1) changed = morph(old, nu, decorators) || changed;
      else if (old.nodeValue !== nu.nodeValue) (old.nodeValue = nu.nodeValue), (changed = true);
      at++;
    }
    for (const left of olds.slice(at)) (left.remove(), (changed = true));
    // An island that decorates the server's markup sees it changed: hydrated again (outermost last).
    if (changed && island(from) && from.hasAttribute("data-hydrated")) decorators.push(from);
    return changed;
  }
  async function redrawServerPage() {
    try {
      const r = await fetch(location.href, { headers: { Accept: "text/html" }, credentials: "same-origin" });
      if (!r.ok || !(r.headers.get("content-type") || "").includes("text/html")) return false;
      const next = new DOMParser().parseFromString(await r.text(), "text/html");
      if (!next.body) return false;
      const [x, y] = [scrollX, scrollY];
      document.title = next.title;
      // Morphed, not replaced: what did not change stays as it is, an island that rendered its own
      // content and was given the same props is kept (its state, its frames), and only what
      // changed is re-rendered. Replacing the body woke every island again and reloaded every frame.
      const decorators = [];
      morph(document.body, next.body, decorators);
      // Islands that decorate the server's markup (not render their own) see it re-rendered: hydrated again.
      for (const el of decorators) if (el.isConnected) globalThis.__sluurp_wake_again?.(el);
      scrollTo(x, y);
      return true;
    } catch {
      return false;
    }
  }
  async function changed(e) {
    let path = e.data || "*";
    if (path.startsWith("-")) path = path.slice(1);
    // From the file changing on disk to the page showing it, in ms.
    const [at] = (e.lastEventId || "").split(":");
    const took = () => (at ? ` in ${Date.now() - Number(at)} ms` : "");
    // A live view's code, run on the server: the views of that name on the page mounted again.
    const view = /^views\/([\w-]+)\.[jt]s$/.exec(path);
    if (view) {
      const n = await globalThis.__sluurp_live_remount?.(view[1]);
      tell(path, n ? "swap" : "unused", at);
      return;
    }
    const paths = path.split("|");
    // Files the page said it handles itself (`__sluurp_hot_claims`, a list of patterns): the Storyboard's stories.
    if ((globalThis.__sluurp_hot_claims ?? []).some((c) => paths.every((p) => c.test(p)))) {
      tell(path, "swap", at);
      return;
    }
    const styled = paths.filter((p) => p.endsWith(".css") && swapStylesheet(p)).length > 0;
    const rest = paths.filter((p) => !p.endsWith(".css"));
    if (!rest.length) {
      if (styled) console.info(`[sluurp] hot-swapped ${path}${took()}`);
      tell(path, styled ? "css" : "unused", at);
      return;
    }
    const server = !!document.querySelector('meta[name="sluurp-rendered"]');
    const page = rest.some((p) => p.endsWith(".html"));
    // Code in a page Bun bundles is Bun's to swap (React Fast Refresh): what was shown for the last version goes,
    // but a build error stays while Bun's panel has it (Bun says when it is fixed; this change may come before).
    if (!server && !page) {
      if (overlay && !bunShows) (dismiss(), seen.clear());
      tell(path, styled ? "css" : "unused", at);
      return;
    }
    // A page drawn on the server: drawn again from it, in place.
    if (server && !page && (await redrawServerPage())) {
      if (overlay) (dismiss(), seen.clear());
      swapStylesheet("_app.css");
      requestAnimationFrame(() => {
        console.info(`[sluurp] drew the page again from the server for ${path}${took()}`);
        tell(path, "swap", at);
      });
      return;
    }
    captureState();
    try {
      sessionStorage.setItem("sluurp.hot.reloading", JSON.stringify({ path, at, why: page ? `${path}: the page itself changed` : "" }));
    } catch {}
    location.reload();
  }
  source.onerror = () => {
    source.close();
    // The server is probably restarting; try again shortly.
    setTimeout(connect, 500);
  };
}

connect();
