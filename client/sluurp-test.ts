/**
 * Testing a component as a person uses it — by what it says and what it is
 * (its role, its name, its label), never by its classes — in a story's
 * `play`, in the Playground, or in a test run.
 *
 *     import { within, userEvent, expect } from "sluurp/test";
 *
 *     export const AddedToCart = {
 *       play: async ({ canvasElement }) => {
 *         const canvas = within(canvasElement);
 *         await userEvent.click(await canvas.findByRole("button", { name: "Add to cart" }));
 *         await expect(await canvas.findByText("Added")).toBeInTheDocument();
 *       },
 *     };
 *
 * The same words as Testing Library and Storybook's `storybook/test`, so a
 * play function written for either reads the same here.
 *
 * Every query, action and expectation is **recorded** (`record`): the
 * Playground's Interactions tab lists them as they run, each passed or
 * failed, and can run a play again up to any step, to see the component as
 * it was then.
 */

/* ------------------------------------------------------------ recording */

export interface Step {
  /** In order, from 1. */
  n: number;
  kind: "query" | "action" | "expect" | "step";
  /** The call, as code: `within(<div#root>).findByRole("button", { name: "Save" })`. */
  call: string;
  status: "running" | "pass" | "fail";
  error?: string;
  /** Inside a `step("…", …)`: how deep. */
  depth: number;
  /** Where in the play it was called: the served file, its line and column (as run, before any source map). */
  at?: { url: string; line: number; column: number };
  /** The element it was about (clicked, checked, found), for showing it on the page. */
  el?: Element;
}

/** The first place on the stack outside this file: the line of the play that made the call. */
const caller = (): Step["at"] => {
  const lines = (new Error().stack ?? "").split("\n").slice(1);
  for (const line of lines) {
    const m = /(https?:\/\/[^\s)]+):(\d+):(\d+)/.exec(line);
    if (m && !/sluurp-test\.js/.test(m[1])) return { url: m[1], line: Number(m[2]), column: Number(m[3]) };
  }
  return undefined;
};

/** Stops a run at a step, when a play is replayed up to it (not a failure). */
export class Paused extends Error {
  constructor() {
    super("paused");
  }
}

type Recorder = {
  steps: Step[];
  onChange: (steps: Step[]) => void;
  /** Held before the call after this many: the run waits there, as Storybook's does. */
  until: number;
  depth: number;
  resume: (() => void) | null;
  stopped: boolean;
};
// On the page, not in this module: a test file may have its own copy of it,
// and its checks must be recorded in the run the runner started.
const live = ((globalThis as any)[Symbol.for("sluurp.test.recorder")] ??= { recorder: null }) as { recorder: Recorder | null };

/** A play being run: its steps as they come, and a hand on it while it waits. */
export interface Run {
  /** Settles when the play ends, is stopped, or fails. */
  done: Promise<{ steps: Step[]; passed: boolean; stopped: boolean }>;
  /** One more call, then wait again. */
  next(): void;
  /** Every call left, without waiting. */
  goOn(): void;
  /** Leave it where it is: the calls not made are not made. */
  stop(): void;
}

/**
 * Run a play with its calls recorded. With `until`, it waits before the
 * call after that many (the component shown as it was then) until `next`,
 * `goOn` or `stop` — a call held rather than thrown at, so going on needs no
 * rendering again. Going back is rendering the story again and running to an
 * earlier step.
 */
export function record(
  play: () => unknown,
  { onChange = () => {}, until = Infinity }: { onChange?: (steps: Step[]) => void; until?: number } = {},
): Run {
  const mine: Recorder = { steps: [], onChange, until, depth: 0, resume: null, stopped: false };
  const release = () => {
    const go = mine.resume;
    mine.resume = null;
    go?.();
  };
  const done = (async () => {
    live.recorder = mine;
    try {
      await play();
      return { steps: mine.steps, passed: mine.steps.every((s) => s.status === "pass"), stopped: false };
    } catch (error) {
      if (error instanceof Paused) return { steps: mine.steps, passed: mine.steps.every((s) => s.status === "pass"), stopped: true };
      // A failure in the play itself, not in a recorded call: said as a step of its own.
      if (!mine.steps.some((s) => s.status === "fail")) {
        mine.steps.push({ n: mine.steps.length + 1, kind: "step", call: "play", status: "fail", error: message(error), depth: 0 });
        mine.onChange([...mine.steps]);
      }
      return { steps: mine.steps, passed: false, stopped: false };
    } finally {
      if (live.recorder === mine) live.recorder = null;
    }
  })();
  return {
    done,
    next: () => {
      mine.until = mine.steps.length + 1;
      release();
    },
    goOn: () => {
      mine.until = Infinity;
      release();
    },
    stop: () => {
      mine.stopped = true;
      release();
    },
  };
}

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** One call, recorded: run, marked passed or failed, and stopped at `until`. */
/** Inside a waitFor's try: calls run, unrecorded. */
let quiet = 0;

async function track<T>(kind: Step["kind"], call: string, run: () => T | Promise<T>): Promise<T> {
  const r = live.recorder;
  if (!r || quiet) return run();
  // Held here, not thrown at: `next` or `goOn` lets it go, `stop` ends the run.
  while (r.steps.length >= r.until) {
    if (r.stopped) throw new Paused();
    await new Promise<void>((go) => (r.resume = go));
  }
  if (r.stopped) throw new Paused();
  live.recorder = r;
  const step: Step = { n: r.steps.length + 1, kind, call, status: "running", depth: r.depth, at: caller(), el: described ?? undefined };
  described = null;
  r.steps.push(step);
  r.onChange([...r.steps]);
  try {
    const value = await run();
    if (value instanceof Element) step.el = value;
    step.status = "pass";
    return value;
  } catch (error) {
    step.status = "fail";
    step.error = message(error);
    throw error;
  } finally {
    r.onChange([...r.steps]);
  }
}

/** A named group of calls, shown as one line with its calls under it. */
export async function step(name: string, run: () => unknown): Promise<void> {
  await track("step", name, async () => {
    if (live.recorder) live.recorder.depth++;
    try {
      await run();
    } finally {
      if (live.recorder) live.recorder.depth--;
    }
  });
}

/* ----------------------------------------------------- describing things */

/** An element as the log names it: `<button#save.primary>`. */
/** The element last named in a call being written: the one its step is about. */
let described: Element | null = null;
export function describe(el: unknown): string {
  if (el instanceof Element) described = el;
  if (!(el instanceof Element)) return typeof el === "string" ? JSON.stringify(el) : String(el);
  const id = el.id ? `#${el.id}` : "";
  const cls = typeof el.className === "string" ? el.className.trim().split(/\s+/).filter((c) => c && !/[[:\]/]/.test(c)).slice(0, 1).map((c) => `.${c}`).join("") : "";
  return `<${el.tagName.toLowerCase()}${id}${cls}>`;
}

const show = (value: unknown): string => {
  if (value instanceof Element) return describe(value);
  if (value instanceof RegExp) return String(value);
  if (value && typeof value === "object") {
    const parts = Object.entries(value).map(([k, v]) => `${k}: ${show(v)}`);
    return `{ ${parts.join(", ")} }`;
  }
  return JSON.stringify(value);
};

/* ------------------------------------------------ roles and names, as read */

/** The role a screen reader gives it: its `role`, or the one its element implies. */
export function roleOf(el: Element): string | null {
  const given = el.getAttribute("role");
  if (given) return given.split(/\s+/)[0];
  const tag = el.tagName.toLowerCase();
  const type = (el.getAttribute("type") || "text").toLowerCase();
  switch (tag) {
    case "button": return "button";
    case "a": return el.hasAttribute("href") ? "link" : null;
    case "input":
      if (["button", "submit", "reset", "image"].includes(type)) return "button";
      if (type === "checkbox") return el.hasAttribute("switch") ? "switch" : "checkbox";
      if (type === "radio") return "radio";
      if (type === "range") return "slider";
      if (type === "number") return "spinbutton";
      if (type === "search") return el.hasAttribute("list") ? "combobox" : "searchbox";
      if (type === "hidden") return null;
      return el.hasAttribute("list") ? "combobox" : "textbox";
    case "textarea": return "textbox";
    case "select": return el.hasAttribute("multiple") || Number(el.getAttribute("size")) > 1 ? "listbox" : "combobox";
    case "option": return "option";
    case "img": return el.getAttribute("alt") === "" ? "presentation" : "img";
    case "svg": return el.getAttribute("aria-label") || el.querySelector("title") ? "img" : null;
    case "h1": case "h2": case "h3": case "h4": case "h5": case "h6": return "heading";
    case "ul": case "ol": return "list";
    case "li": return "listitem";
    case "nav": return "navigation";
    case "main": return "main";
    case "header": return el.closest("article, aside, main, nav, section") ? null : "banner";
    case "footer": return el.closest("article, aside, main, nav, section") ? null : "contentinfo";
    case "aside": return "complementary";
    case "form": return "form";
    case "dialog": return "dialog";
    case "table": return "table";
    case "tr": return "row";
    case "td": return "cell";
    case "th": return el.getAttribute("scope") === "row" ? "rowheader" : "columnheader";
    case "progress": return "progressbar";
    case "hr": return "separator";
    case "article": return "article";
    case "section": return el.hasAttribute("aria-label") || el.hasAttribute("aria-labelledby") ? "region" : null;
    default: return null;
  }
}

const text = (el: Element) => (el.textContent ?? "").replace(/\s+/g, " ").trim();

/** Its accessible name: what a screen reader says it is called. */
export function nameOf(el: Element): string {
  const labelledby = el.getAttribute("aria-labelledby");
  if (labelledby) {
    const named = labelledby.split(/\s+/).map((id) => el.ownerDocument.getElementById(id)).filter(Boolean) as Element[];
    if (named.length) return named.map(text).join(" ");
  }
  const aria = el.getAttribute("aria-label");
  if (aria?.trim()) return aria.trim();
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement) {
    const labels = (el as HTMLInputElement).labels;
    if (labels && labels.length) return [...labels].map(text).join(" ");
    if (el instanceof HTMLInputElement && ["button", "submit", "reset"].includes(el.type)) return el.value;
  }
  const alt = el.getAttribute("alt");
  if (alt) return alt;
  if (el.tagName.toLowerCase() === "svg") return text(el.querySelector("title") ?? el);
  const role = roleOf(el);
  // Named by what they hold: buttons, links, headings, cells, options…
  if (role && !["textbox", "searchbox", "combobox", "listbox", "list", "navigation", "main", "form", "table", "region", "dialog"].includes(role)) {
    return text(el);
  }
  return el.getAttribute("title") ?? "";
}

type Matcher = string | RegExp | ((content: string, el: Element) => boolean);
const matches = (content: string, want: Matcher, el: Element, exact = true) =>
  typeof want === "function" ? want(content, el) :
  want instanceof RegExp ? want.test(content) :
  exact ? content === want : content.toLowerCase().includes(want.toLowerCase());

/** Shown to a person: not hidden, not display:none, anywhere up its tree. */
const shown = (el: Element): boolean => {
  for (let at: Element | null = el; at; at = at.parentElement) {
    if (at.hasAttribute("hidden") || at.getAttribute("aria-hidden") === "true") return false;
    const s = getComputedStyle(at);
    if (s.display === "none" || s.visibility === "hidden") return false;
  }
  return true;
};

/* -------------------------------------------------------------- queries */

type Found = Element[];
type Finder = (root: Element) => Found;

const byRole = (role: string, { name, hidden = false, level, checked, selected, pressed, expanded }: { name?: Matcher; hidden?: boolean; level?: number; checked?: boolean; selected?: boolean; pressed?: boolean; expanded?: boolean } = {}): Finder => (root) =>
  [...root.querySelectorAll("*")].filter((el) =>
    roleOf(el) === role &&
    (hidden || shown(el)) &&
    (name === undefined || matches(nameOf(el), name, el)) &&
    (level === undefined || Number(el.getAttribute("aria-level") ?? el.tagName.slice(1)) === level) &&
    (checked === undefined || ((el as HTMLInputElement).checked ?? el.getAttribute("aria-checked") === "true") === checked) &&
    (selected === undefined || (el.getAttribute("aria-selected") === "true") === selected) &&
    (pressed === undefined || (el.getAttribute("aria-pressed") === "true") === pressed) &&
    (expanded === undefined || (el.getAttribute("aria-expanded") === "true") === expanded));

const byText = (want: Matcher, { exact = true, selector = "*" }: { exact?: boolean; selector?: string } = {}): Finder => (root) =>
  [...root.querySelectorAll(selector)].filter((el) => {
    if (!shown(el) || ["SCRIPT", "STYLE"].includes(el.tagName)) return false;
    const own = text(el);
    if (!matches(own, want, el, exact)) return false;
    // The innermost: not a wrapper whose child says the same.
    return ![...el.children].some((c) => matches(text(c), want, c, exact));
  });

const byLabel = (want: Matcher, { exact = true }: { exact?: boolean } = {}): Finder => (root) =>
  [...root.querySelectorAll("input, textarea, select, [role=textbox], [role=combobox], [role=checkbox], [role=switch], [role=slider]")].filter((el) => shown(el) && matches(nameOf(el), want, el, exact));

const byPlaceholder = (want: Matcher, { exact = true }: { exact?: boolean } = {}): Finder => (root) =>
  [...root.querySelectorAll("[placeholder]")].filter((el) => matches(el.getAttribute("placeholder") ?? "", want, el, exact));

const byTestId = (id: string): Finder => (root) => [...root.querySelectorAll(`[data-testid="${CSS.escape(id)}"]`)];

const one = (found: Found, what: string): Element => {
  if (found.length === 0) throw new Error(`Found nothing: ${what}`);
  if (found.length > 1) throw new Error(`Found ${found.length}, wanted one: ${what}`);
  return found[0];
};

const waitFor = async <T>(check: () => T, { timeout = 1000, interval = 30 }: { timeout?: number; interval?: number } = {}): Promise<T> => {
  const until = performance.now() + timeout;
  let last: unknown;
  for (;;) {
    // Each try is the one step waitFor already is: the checks inside it are not steps of their own, so a try that
    // missed before one that held does not leave a failure behind.
    quiet++;
    try {
      return await check();
    } catch (error) {
      last = error;
    } finally {
      quiet--;
    }
    if (performance.now() > until) throw last;
    await new Promise((r) => setTimeout(r, interval));
  }
};

/** Retry `check` until it stops throwing (or `timeout` ms pass). */
export const waitForIt = <T>(check: () => T, options?: { timeout?: number }) =>
  track("query", `waitFor(…)`, () => waitFor(check, options));

function queries(root: Element) {
  const at = describe(root);
  const set = <A extends unknown[]>(kind: string, finder: (...a: A) => Finder) => {
    const label = (a: A) => `within(${at}).%s${kind}(${a.map(show).join(", ")})`;
    return {
      [`getBy${kind}`]: (...a: A) => { const f = finder(...a)(root); return one(f, label(a).replace("%s", "getBy")); },
      [`getAllBy${kind}`]: (...a: A) => { const f = finder(...a)(root); if (!f.length) throw new Error(`Found nothing: ${label(a).replace("%s", "getAllBy")}`); return f; },
      [`queryBy${kind}`]: (...a: A) => { const f = finder(...a)(root); return f.length === 1 ? f[0] : f.length ? one(f, kind) : null; },
      [`queryAllBy${kind}`]: (...a: A) => finder(...a)(root),
      [`findBy${kind}`]: (...a: A) => track("query", label(a).replace("%s", "findBy"), () => waitFor(() => one(finder(...a)(root), label(a).replace("%s", "findBy")))),
      [`findAllBy${kind}`]: (...a: A) => track("query", label(a).replace("%s", "findAllBy"), () => waitFor(() => { const f = finder(...a)(root); if (!f.length) throw new Error(`Found nothing: ${label(a).replace("%s", "findAllBy")}`); return f; })),
    };
  };
  return {
    ...set("Role", byRole),
    ...set("Text", byText),
    ...set("LabelText", byLabel),
    ...set("PlaceholderText", byPlaceholder),
    ...set("TestId", byTestId),
  } as unknown as Queries;
}

type Q<A extends unknown[]> = {
  get: (...a: A) => HTMLElement;
  getAll: (...a: A) => HTMLElement[];
  query: (...a: A) => HTMLElement | null;
  queryAll: (...a: A) => HTMLElement[];
  find: (...a: A) => Promise<HTMLElement>;
  findAll: (...a: A) => Promise<HTMLElement[]>;
};
type RoleArgs = [role: string, options?: { name?: Matcher; hidden?: boolean; level?: number; checked?: boolean; selected?: boolean; pressed?: boolean; expanded?: boolean }];
type TextArgs = [text: Matcher, options?: { exact?: boolean; selector?: string }];
type LabelArgs = [text: Matcher, options?: { exact?: boolean }];
export interface Queries {
  getByRole: Q<RoleArgs>["get"]; getAllByRole: Q<RoleArgs>["getAll"]; queryByRole: Q<RoleArgs>["query"]; queryAllByRole: Q<RoleArgs>["queryAll"]; findByRole: Q<RoleArgs>["find"]; findAllByRole: Q<RoleArgs>["findAll"];
  getByText: Q<TextArgs>["get"]; getAllByText: Q<TextArgs>["getAll"]; queryByText: Q<TextArgs>["query"]; queryAllByText: Q<TextArgs>["queryAll"]; findByText: Q<TextArgs>["find"]; findAllByText: Q<TextArgs>["findAll"];
  getByLabelText: Q<LabelArgs>["get"]; getAllByLabelText: Q<LabelArgs>["getAll"]; queryByLabelText: Q<LabelArgs>["query"]; queryAllByLabelText: Q<LabelArgs>["queryAll"]; findByLabelText: Q<LabelArgs>["find"]; findAllByLabelText: Q<LabelArgs>["findAll"];
  getByPlaceholderText: Q<LabelArgs>["get"]; queryByPlaceholderText: Q<LabelArgs>["query"]; findByPlaceholderText: Q<LabelArgs>["find"];
  getByTestId: Q<[string]>["get"]; queryByTestId: Q<[string]>["query"]; findByTestId: Q<[string]>["find"];
}

/** The queries, looking inside `element` only. */
export const within = (element: Element): Queries => queries(element);
/** The queries on the whole page. */
export const screen: Queries = new Proxy({} as Queries, { get: (_, key) => (queries(document.body) as any)[key] });

/* -------------------------------------------------------------- actions */

const pointer = (el: Element, type: string) =>
  el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", isPrimary: true, button: 0 }));
const mouse = (el: Element, type: string, detail = 1) =>
  el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, composed: true, button: 0, detail }));

const usable = (el: Element) => {
  if ((el as HTMLButtonElement).disabled || el.getAttribute("aria-disabled") === "true") throw new Error(`${describe(el)} is disabled`);
  if (!shown(el)) throw new Error(`${describe(el)} is not shown`);
};

/** Set an input's value as typing does: through the native setter, so the page's own listeners see it. */
const setValue = (el: HTMLInputElement | HTMLTextAreaElement, value: string) => {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, value);
};

const KEYS: Record<string, string> = { Enter: "Enter", Escape: "Escape", Tab: "Tab", Backspace: "Backspace", ArrowUp: "ArrowUp", ArrowDown: "ArrowDown", ArrowLeft: "ArrowLeft", ArrowRight: "ArrowRight", Space: " ", Home: "Home", End: "End" };

const press = (el: Element, key: string) => {
  const opts = { key, bubbles: true, cancelable: true, composed: true };
  const go = el.dispatchEvent(new KeyboardEvent("keydown", opts));
  if (go && key === "Enter" && el instanceof HTMLInputElement && el.form) el.form.requestSubmit();
  if (go && (key === "Enter" || key === " ") && el instanceof HTMLButtonElement) el.click();
  el.dispatchEvent(new KeyboardEvent("keyup", opts));
};

/** Text with `{Enter}`-style keys in it, as pieces: characters and named keys. */
const pieces = (typed: string) => {
  const out: { key: string; char?: string }[] = [];
  for (let i = 0; i < typed.length; i++) {
    const brace = typed[i] === "{" ? typed.indexOf("}", i) : -1;
    if (brace > i && KEYS[typed.slice(i + 1, brace)]) {
      out.push({ key: KEYS[typed.slice(i + 1, brace)] });
      i = brace;
    } else out.push({ key: typed[i], char: typed[i] });
  }
  return out;
};

const settle = () => new Promise((r) => setTimeout(r, 0));

export const userEvent = {
  /** Pointer down, up, click: what a click is, with focus moving to it. */
  click: (el: Element) =>
    track("action", `userEvent.click(${describe(el)})`, async () => {
      usable(el);
      pointer(el, "pointerover"); pointer(el, "pointerenter"); mouse(el, "mouseover");
      pointer(el, "pointerdown"); mouse(el, "mousedown");
      (el as HTMLElement).focus?.();
      pointer(el, "pointerup"); mouse(el, "mouseup");
      (el as HTMLElement).click();
      await settle();
    }),
  dblClick: (el: Element) =>
    track("action", `userEvent.dblClick(${describe(el)})`, async () => {
      usable(el);
      (el as HTMLElement).click(); (el as HTMLElement).click();
      mouse(el, "dblclick", 2);
      await settle();
    }),
  hover: (el: Element) =>
    track("action", `userEvent.hover(${describe(el)})`, async () => {
      pointer(el, "pointerover"); pointer(el, "pointerenter"); mouse(el, "mouseover"); mouse(el, "mouseenter");
      await settle();
    }),
  unhover: (el: Element) =>
    track("action", `userEvent.unhover(${describe(el)})`, async () => {
      pointer(el, "pointerout"); pointer(el, "pointerleave"); mouse(el, "mouseout"); mouse(el, "mouseleave");
      await settle();
    }),
  /** Typed into it, a key at a time, `{Enter}` and the like pressed. */
  type: (el: Element, typed: string) =>
    track("action", `userEvent.type(${describe(el)}, ${JSON.stringify(typed)})`, async () => {
      usable(el);
      (el as HTMLElement).focus();
      for (const p of pieces(typed)) {
        if (p.char !== undefined && (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement)) {
          el.dispatchEvent(new KeyboardEvent("keydown", { key: p.key, bubbles: true, cancelable: true }));
          setValue(el, el.value + p.char);
          el.dispatchEvent(new InputEvent("input", { bubbles: true, data: p.char, inputType: "insertText" }));
          el.dispatchEvent(new KeyboardEvent("keyup", { key: p.key, bubbles: true }));
        } else if (p.key === "Backspace" && (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement)) {
          setValue(el, el.value.slice(0, -1));
          el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "deleteContentBackward" }));
        } else press(el, p.key);
        await settle();
      }
      el.dispatchEvent(new Event("change", { bubbles: true }));
    }),
  /** Emptied, as selecting all and deleting does. */
  clear: (el: Element) =>
    track("action", `userEvent.clear(${describe(el)})`, async () => {
      usable(el);
      (el as HTMLElement).focus();
      setValue(el as HTMLInputElement, "");
      el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "deleteContentBackward" }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
      await settle();
    }),
  /** Keys pressed where the focus is: `userEvent.keyboard("{Escape}")`. */
  keyboard: (typed: string) =>
    track("action", `userEvent.keyboard(${JSON.stringify(typed)})`, async () => {
      const at = document.activeElement ?? document.body;
      for (const p of pieces(typed)) press(at, p.key);
      await settle();
    }),
  /** Tab to the next thing that takes focus. */
  tab: () =>
    track("action", "userEvent.tab()", async () => {
      const all = [...document.querySelectorAll<HTMLElement>("a[href], button, input, select, textarea, [tabindex]:not([tabindex='-1'])")].filter((e) => !(e as HTMLButtonElement).disabled && shown(e));
      const i = all.indexOf(document.activeElement as HTMLElement);
      all[(i + 1) % all.length]?.focus();
      await settle();
    }),
  /** An option of a native select chosen, by its value or its words. */
  selectOptions: (el: Element, value: string) =>
    track("action", `userEvent.selectOptions(${describe(el)}, ${JSON.stringify(value)})`, async () => {
      usable(el);
      const select = el as HTMLSelectElement;
      const option = [...select.options].find((o) => o.value === value || o.text === value);
      if (!option) throw new Error(`${describe(el)} has no option ${JSON.stringify(value)}`);
      select.value = option.value;
      select.dispatchEvent(new Event("input", { bubbles: true }));
      select.dispatchEvent(new Event("change", { bubbles: true }));
      await settle();
    }),
  /**
   * Files picked, as the browser's file chooser gives them: on a file input
   * (or the one inside a label or drop area given), its `accept` honoured as
   * the chooser would, then input and change.
   */
  upload: (el: Element, files: File | File[]) =>
    track("action", `userEvent.upload(${describe(el)}, ${[files].flat().map((f) => JSON.stringify(f.name)).join(", ")})`, async () => {
      const input = (el instanceof HTMLInputElement ? el : el.querySelector("input[type=file]") ?? (el as HTMLLabelElement).control) as HTMLInputElement | null;
      if (!input || input.type !== "file") throw new Error(`${describe(el)} is not a file input and holds none`);
      usable(input);
      const accept = input.accept.split(",").map((a) => a.trim().toLowerCase()).filter(Boolean);
      const ok = (f: File) => !accept.length || accept.some((a) => (a.startsWith(".") ? f.name.toLowerCase().endsWith(a) : a.endsWith("/*") ? f.type.startsWith(a.slice(0, -1)) : f.type === a));
      const picked = [files].flat().filter(ok).slice(0, input.multiple ? undefined : 1);
      const list = new DataTransfer();
      picked.forEach((f) => list.items.add(f));
      input.files = list.files;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
      await settle();
    }),
};

/* ---------------------------------------------------------- expectations */

const same = (a: unknown, b: unknown): boolean => {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || !a || !b) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => same((a as any)[k], (b as any)[k]));
};

const valueOf = (el: Element) =>
  el instanceof HTMLInputElement && el.type === "checkbox" ? el.checked :
  el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement ? el.value :
  el.getAttribute("aria-valuenow") ?? text(el);

function matchers(actual: unknown, negated: boolean) {
  const el = actual as Element;
  const check = (name: string, pass: boolean, says: string, args: unknown[] = []) =>
    track("expect", `expect(${show(actual)})${negated ? ".not" : ""}.${name}(${args.map(show).join(", ")})`, () => {
      if (pass === negated) throw new Error(`${negated ? "Expected not: " : "Expected: "}${says}`);
    });
  return {
    toBeInTheDocument: () => check("toBeInTheDocument", el instanceof Element && el.isConnected, `${describe(el)} in the document`),
    toBeVisible: () => check("toBeVisible", el instanceof Element && el.isConnected && shown(el), `${describe(el)} visible`),
    toBeDisabled: () => check("toBeDisabled", !!(el as HTMLButtonElement).disabled || el.getAttribute("aria-disabled") === "true", `${describe(el)} disabled`),
    toBeEnabled: () => check("toBeEnabled", !(el as HTMLButtonElement).disabled && el.getAttribute("aria-disabled") !== "true", `${describe(el)} enabled`),
    toBeChecked: () => check("toBeChecked", (el as HTMLInputElement).checked === true || el.getAttribute("aria-checked") === "true", `${describe(el)} checked`),
    toHaveFocus: () => check("toHaveFocus", document.activeElement === el, `${describe(el)} focused, not ${describe(document.activeElement)}`),
    toHaveTextContent: (want: string | RegExp) => check("toHaveTextContent", matches(text(el), want, el, false), `${describe(el)} to say ${show(want)}, it says ${JSON.stringify(text(el))}`, [want]),
    toHaveAccessibleName: (want: string | RegExp) => check("toHaveAccessibleName", matches(nameOf(el), want, el), `${describe(el)} named ${show(want)}, it is ${JSON.stringify(nameOf(el))}`, [want]),
    toHaveAttribute: (name: string, value?: string) => check("toHaveAttribute", el.hasAttribute(name) && (value === undefined || el.getAttribute(name) === value), `${describe(el)} with ${name}${value === undefined ? "" : `="${value}"`}, it has ${JSON.stringify(el.getAttribute(name))}`, value === undefined ? [name] : [name, value]),
    toHaveClass: (name: string) => check("toHaveClass", el.classList.contains(name), `${describe(el)} with class ${name}`, [name]),
    toHaveValue: (want: unknown) => check("toHaveValue", same(valueOf(el), want), `${describe(el)} with value ${show(want)}, it has ${show(valueOf(el))}`, [want]),
    toBe: (want: unknown) => check("toBe", Object.is(actual, want), `${show(actual)} to be ${show(want)}`, [want]),
    toEqual: (want: unknown) => check("toEqual", same(actual, want), `${show(actual)} to equal ${show(want)}`, [want]),
    toBeTruthy: () => check("toBeTruthy", !!actual, `${show(actual)} truthy`),
    toBeFalsy: () => check("toBeFalsy", !actual, `${show(actual)} falsy`),
    toBeNull: () => check("toBeNull", actual === null, `${show(actual)} to be null`),
    toBeUndefined: () => check("toBeUndefined", actual === undefined, `${show(actual)} to be undefined`),
    toBeDefined: () => check("toBeDefined", actual !== undefined, `${show(actual)} to be defined`),
    toContain: (want: unknown) => check("toContain", (actual as any)?.includes?.(want) === true, `${show(actual)} to contain ${show(want)}`, [want]),
    toHaveLength: (n: number) => check("toHaveLength", (actual as any)?.length === n, `length ${n}, it is ${(actual as any)?.length}`, [n]),
    toBeLessThanOrEqual: (n: number) => check("toBeLessThanOrEqual", (actual as number) <= n, `${show(actual)} at most ${show(n)}`, [n]),
    toBeLessThan: (n: number) => check("toBeLessThan", (actual as number) < n, `${show(actual)} under ${show(n)}`, [n]),
    toBeGreaterThan: (n: number) => check("toBeGreaterThan", (actual as number) > n, `${show(actual)} over ${show(n)}`, [n]),
    toBeCloseTo: (n: number, digits = 2) => check("toBeCloseTo", Math.abs((actual as number) - n) < 10 ** -digits / 2, `${show(actual)} close to ${show(n)}`, [n, digits]),
  };
}

type Matchers = ReturnType<typeof matchers>;
/** What `actual` should be. Every check is awaited and recorded. */
function expectOf(actual: Locator): ReturnType<typeof locatorMatchers> & { not: ReturnType<typeof locatorMatchers> };
function expectOf(actual: Page): ReturnType<typeof pageMatchers> & { not: ReturnType<typeof pageMatchers> };
function expectOf(actual: unknown): Matchers & { not: Matchers };
function expectOf(actual: unknown): any {
  // A locator or a page: checks asked again until they hold, as Playwright's are.
  if ((actual as any)?.[Symbol.for("sluurp.test.locator")]) return Object.assign(locatorMatchers(actual as Locator, false), { not: locatorMatchers(actual as Locator, true) });
  if ((actual as any)?.[Symbol.for("sluurp.test.page")]) return Object.assign(pageMatchers(actual as Page, false), { not: pageMatchers(actual as Page, true) });
  return Object.assign(matchers(actual, false), { not: matchers(actual, true) });
}
export const expect = Object.assign(expectOf, {
  /** Asked again until it holds: `await expect.poll(() => rows()).toBe(3)`. */
  poll: (ask: () => unknown, options: { timeout?: number } = {}) => pollMatchers(ask, options.timeout),
});

/* ------------------------------------------------------------------ leaks */

/** Something a component started and left running after it was put away. */
export interface Leak {
  kind: "interval" | "animation loop" | "timer loop" | "listener" | "observer";
  what: string;
  /** Where it was started: the first line of the stack outside the runtime. */
  where: string;
}

type Held = { gen: number; kind: Leak["kind"]; what: string; where: string; targets?: Set<WeakRef<Element>> };
let gen = 0;
let current = 0;
const names = new Map<number, string>();
const held = new Map<unknown, Held>();
const reported: { component: string; leaks: Leak[] }[] = [];
let patched = false;
/** Inside a timer's or a frame's callback: what it starts again is a loop. */
let inTimer = false, inFrame = false;

const whereFrom = () => {
  const lines = (new Error().stack ?? "").split("\n").slice(1).map((l) => l.trim()).filter((l) => l && !/sluurp-test|sluurp-jsx-runtime|sluurp-reactive/.test(l));
  return (lines[0] ?? "").replace(/^at\s+/, "").replace(/\?[^:)]*/, "");
};

/** Runs `f` as part of the generation that started it: what it starts belongs there too. */
const within_ = <A extends unknown[], R>(g: number, f: (...a: A) => R) => (...a: A): R => {
  const was = current;
  current = g;
  try { return f(...a); } finally { current = was; }
};

function patch() {
  if (patched) return;
  patched = true;
  const w = globalThis as any;
  const [setI, clearI, setT, clearT, raf, caf] = [w.setInterval, w.clearInterval, w.setTimeout, w.clearTimeout, w.requestAnimationFrame, w.cancelAnimationFrame];
  w.setInterval = (f: any, ms?: number, ...rest: unknown[]) => {
    const g = current;
    const id = setI(typeof f === "function" ? within_(g, f) : f, ms, ...rest);
    if (g) held.set(`i${id}`, { gen: g, kind: "interval", what: `every ${ms ?? 0} ms`, where: whereFrom() });
    return id;
  };
  w.clearInterval = (id: number) => { held.delete(`i${id}`); clearI(id); };
  w.setTimeout = (f: any, ms?: number, ...rest: unknown[]) => {
    const g = current;
    let id: number;
    const run = typeof f === "function" ? (...a: unknown[]) => {
      held.delete(`t${id}`);
      const was = inTimer;
      inTimer = true;
      try { return within_(g, f)(...a); } finally { inTimer = was; }
    } : f;
    id = setT(run, ms, ...rest);
    // Only one set again from its own callback: a single timer ends by itself.
    if (g && inTimer) held.set(`t${id}`, { gen: g, kind: "timer loop", what: `every ${ms ?? 0} ms`, where: whereFrom() });
    return id;
  };
  w.clearTimeout = (id: number) => { held.delete(`t${id}`); clearT(id); };
  if (raf) {
    w.requestAnimationFrame = (f: FrameRequestCallback) => {
      const g = current;
      let id: number;
      id = raf((t: number) => {
        held.delete(`r${id}`);
        const was = inFrame;
        inFrame = true;
        try { within_(g, f)(t); } finally { inFrame = was; }
      });
      if (g && inFrame) held.set(`r${id}`, { gen: g, kind: "animation loop", what: "every frame", where: whereFrom() });
      return id;
    };
    w.cancelAnimationFrame = (id: number) => { held.delete(`r${id}`); caf(id); };
  }
  // Listeners on what outlives a component: the window and the document.
  const add = EventTarget.prototype.addEventListener, remove = EventTarget.prototype.removeEventListener;
  const lasting = (t: unknown) => t === w || t === document || t === document.documentElement || t === document.body;
  const keys = new WeakMap<object, Map<string, object>>();
  EventTarget.prototype.addEventListener = function (type: string, listener: any, options?: any) {
    const g = current;
    if (g && listener && lasting(this)) {
      const capture = typeof options === "boolean" ? options : !!options?.capture;
      const k = `${type}:${capture}`;
      const key = {};
      let m = keys.get(listener);
      if (!m) keys.set(listener, (m = new Map()));
      if (!m.has(k)) {
        m.set(k, key);
        held.set(key, { gen: g, kind: "listener", what: `"${type}" on the ${this === w ? "window" : "document"}`, where: whereFrom() });
      }
    }
    return add.call(this, type, listener, options);
  };
  EventTarget.prototype.removeEventListener = function (type: string, listener: any, options?: any) {
    const capture = typeof options === "boolean" ? options : !!options?.capture;
    const key = listener && keys.get(listener)?.get(`${type}:${capture}`);
    if (key) { held.delete(key); keys.get(listener)!.delete(`${type}:${capture}`); }
    return remove.call(this, type, listener, options);
  };
  // Observers that were never disconnected.
  for (const name of ["ResizeObserver", "IntersectionObserver", "MutationObserver"]) {
    const Base = w[name];
    if (!Base) continue;
    w[name] = class extends Base {
      constructor(cb: any, opts?: any) {
        const g = current;
        super(typeof cb === "function" ? within_(g, cb) : cb, opts);
        (this as any).__gen = g;
        (this as any).__where = whereFrom();
      }
      observe(target: Element, opts?: any) {
        if ((this as any).__gen) {
          const h = held.get(this) ?? { gen: (this as any).__gen, kind: "observer" as const, what: name, where: (this as any).__where, targets: new Set<WeakRef<Element>>() };
          h.targets!.add(new WeakRef(target));
          held.set(this, h);
        }
        return super.observe(target, opts);
      }
      disconnect() { held.delete(this); return super.disconnect(); }
    };
  }
}

/**
 * Watches what a component starts from now on (timers, animation frames,
 * listeners on the window, observers), as the kit's screen shows it; when
 * the next one is watched, what the last one left running is reported a
 * moment later: warned in the console and kept in `leaks()`.
 */
export function watchLeaks(component: string) {
  patch();
  const before = current || gen;
  gen += 1;
  names.set(gen, component);
  current = gen;
  if (before) setTimeoutUnwatched(() => report(before), 1000);
}

const setTimeoutUnwatched = (f: () => void, ms: number) => {
  const was = current;
  current = 0;
  try { setTimeout(f, ms); } finally { current = was; }
};

function report(g: number) {
  // An observer goes with what it watches; only one on the page itself (the document, its body) outlives the component.
  const whole = (t?: Element) => t === document.documentElement || t === document.body || (t as unknown) === document;
  const watching = (h: Held) => !h.targets || [...h.targets].some((t) => whole(t.deref()));
  const left = [...held.values()].filter((h) => h.gen === g && watching(h));
  if (!left.length) return;
  // One line each, alike ones counted: a loop requests a frame many times from one place.
  const seen = new Map<string, Leak & { n: number }>();
  for (const h of left) {
    const k = `${h.kind}|${h.what}|${h.where}`;
    const had = seen.get(k);
    if (had) had.n++;
    else seen.set(k, { kind: h.kind, what: h.what, where: h.where, n: 1 });
  }
  const leaks = [...seen.values()];
  const component = names.get(g) ?? "?";
  reported.push({ component, leaks });
  dispatchEvent(new CustomEvent("sluurp:leak", { detail: { component, leaks } }));
  console.warn(`[sluurp] ${component} left running after it was put away:\n${leaks.map((l) => `  ${l.kind}${l.n > 1 ? ` ×${l.n}` : ""}: ${l.what}, from ${l.where}`).join("\n")}`);
}

/** What the watched components left running, component by component. */
export const leaks = () => reported.slice();

/* ------------------------------------------------------------------ tests */

/**
 * Tests of a whole app, as Playwright writes them: `tests/*.test.tsx` in the
 * app, run by the admin's Tests screen or by `sluurp test`. Each gets a
 * `page`, the app in a frame driven as a person would, and `request` and
 * `admin` for the API (as nobody, and as the superuser running the tests):
 *
 *     import { test, expect } from "sluurp/test";
 *
 *     test("a note is added", async ({ page }) => {
 *       await page.goto("/notes");
 *       await page.getByLabel("Title").fill("Milk");
 *       await page.getByRole("button", { name: "Add" }).click();
 *       await expect(page.getByText("Milk")).toBeVisible();
 *     });
 */

export interface Fixtures {
  page: Page;
  /** The API as nobody signed in. */
  request: Api;
  /** The API as the superuser running the tests: for setting things up. */
  admin: Api;
  /**
   * The API as a person signed in: `await person()`, or one by name, `await person("lisa")`, made on first use
   * (`lisa@test.local`, verified) and the same person after. A test that needs a person with more to them makes
   * one with `admin`.
   */
  person: (name?: string) => Promise<Api>;
}

/** People to sign in as, made once each for a run: what `person` in the fixtures is. */
export function people(base: string, admin: Api, project = ""): (name?: string) => Promise<Api> {
  const made = new Map<string, Promise<Api>>();
  return (name = "user") => {
    const key = name.toLowerCase().replace(/[^a-z0-9._-]/g, "");
    if (!made.has(key)) {
      made.set(key, (async () => {
        const email = `${key}@test.local`;
        const password = "test-password-1";
        // Already there from an earlier file of the run: signed in all the same.
        await admin.post("/api/collections/_users/records", { data: { email, password, verified: true } });
        const r = await api(base, "", project).post("/api/collections/_users/auth-with-password", { data: { identity: email, password } });
        if (!r.ok) throw new Error(`${email} could not sign in: ${await r.text()}`);
        return api(base, (await r.json()).token, project);
      })());
    }
    return made.get(key)!;
  };
}
export type TestBody = (fixtures: Fixtures) => unknown;
export interface TestCase {
  title: string[];
  body: TestBody;
  only?: boolean;
  skip?: boolean;
  timeout?: number;
}
type Hook = { path: string[]; body: TestBody };
interface Registry {
  tests: TestCase[];
  beforeEach: Hook[];
  afterEach: Hook[];
  beforeAll: Hook[];
  afterAll: Hook[];
}
// Kept on the page, not in this module: a test file and the runner may each
// have their own copy of it (one bundled, one not), and must share one list.
const shared = ((globalThis as any)[Symbol.for("sluurp.tests")] ??= {
  registry: { tests: [], beforeEach: [], afterEach: [], beforeAll: [], afterAll: [] },
  path: [],
}) as { registry: Registry; path: string[] };

const add = (title: string, body: TestBody, extra: Partial<TestCase> = {}) => shared.registry.tests.push({ title: [...shared.path, title], body, ...extra });
/** One test: a name and what it does. */
export const test = Object.assign((title: string, body: TestBody) => add(title, body), {
  /** Only these run, when any say so. */
  only: (title: string, body: TestBody) => add(title, body, { only: true }),
  /** Kept, not run. */
  skip: (title: string, body: TestBody) => add(title, body, { skip: true }),
  /** Tests under one name, sharing hooks. */
  describe: (title: string, body: () => void) => {
    const was = shared.path;
    shared.path = [...shared.path, title];
    try { body(); } finally { shared.path = was; }
  },
  beforeEach: (body: TestBody) => shared.registry.beforeEach.push({ path: shared.path, body }),
  afterEach: (body: TestBody) => shared.registry.afterEach.push({ path: shared.path, body }),
  beforeAll: (body: TestBody) => shared.registry.beforeAll.push({ path: shared.path, body }),
  afterAll: (body: TestBody) => shared.registry.afterAll.push({ path: shared.path, body }),
});

/** The tests a module declares when it is loaded: `load` imports it. */
export async function testsOf(load: () => Promise<unknown>): Promise<Registry> {
  const was = shared.registry;
  shared.registry = { tests: [], beforeEach: [], afterEach: [], beforeAll: [], afterAll: [] };
  shared.path = [];
  try {
    await load();
    return shared.registry;
  } finally {
    shared.registry = was;
  }
}

/* ------------------------------------------------------------ the API */

export interface Answer {
  status: number;
  ok: boolean;
  headers: Headers;
  json(): Promise<any>;
  text(): Promise<string>;
}
/** What a call may carry besides its body: headers of its own (`X-Sluurp-Reason`). */
type Extra = { data?: unknown; headers?: Record<string, string> };
export interface Api {
  get(path: string, options?: { params?: Record<string, string>; headers?: Record<string, string> }): Promise<Answer>;
  post(path: string, options?: Extra): Promise<Answer>;
  patch(path: string, options?: Extra): Promise<Answer>;
  put(path: string, options?: Extra): Promise<Answer>;
  delete(path: string, options?: { headers?: Record<string, string> }): Promise<Answer>;
}
/** The API at `base`, as whoever `token` says (nobody without one), in `project` when one is named. */
export function api(base: string, token = "", project = ""): Api {
  const send = async (method: string, where: string, data?: unknown, params?: Record<string, string>, extra?: Record<string, string>) => {
    const url = new URL(where, base);
    for (const [k, v] of Object.entries(params ?? {})) url.searchParams.set(k, v);
    // A Blob goes as itself, a file of its own type; anything else as JSON.
    const file = data instanceof Blob;
    const r = await fetch(url, {
      method,
      headers: { ...extra, ...(token ? { Authorization: token } : {}), ...(project ? { "X-Sluurp-Project": project } : {}), ...(data !== undefined ? { "Content-Type": file ? data.type : "application/json" } : {}) },
      body: data === undefined ? undefined : file ? data : JSON.stringify(data),
    });
    const body = await r.text();
    return { status: r.status, ok: r.ok, headers: r.headers, text: async () => body, json: async () => JSON.parse(body || "null") };
  };
  return {
    get: (p, o) => send("GET", p, undefined, o?.params, o?.headers),
    post: (p, o) => send("POST", p, o?.data ?? {}, undefined, o?.headers),
    patch: (p, o) => send("PATCH", p, o?.data ?? {}, undefined, o?.headers),
    put: (p, o) => send("PUT", p, o?.data ?? {}, undefined, o?.headers),
    delete: (p, o) => send("DELETE", p, undefined, undefined, o?.headers),
  };
}

/* ----------------------------------------------------------- the page */

const TIMEOUT = 5000;
const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
/** Asked again until it answers, or the time is up. */
async function until<T>(ask: () => T | undefined | null | false, what: () => string, timeout = TIMEOUT): Promise<T> {
  const end = performance.now() + timeout;
  for (;;) {
    const got = ask();
    if (got) return got;
    if (performance.now() > end) throw new Error(what());
    await pause(50);
  }
}

/** The app in a frame, driven as a person would. */
const PAGE = Symbol.for("sluurp.test.page");
const LOCATOR = Symbol.for("sluurp.test.locator");

export class Page {
  readonly [PAGE] = true;
  constructor(readonly frame: HTMLIFrameElement, readonly baseURL: string) {}
  get document(): Document { return this.frame.contentDocument!; }
  get window(): Window { return this.frame.contentWindow!; }
  /** Opens a page of the app and waits for it to be rendered. */
  goto(where: string) {
    return track("action", `page.goto(${JSON.stringify(where)})`, async () => {
      const loaded = new Promise<void>((ok) => this.frame.addEventListener("load", () => ok(), { once: true }));
      this.frame.src = new URL(where, this.baseURL).href;
      await loaded;
      await pause(50);
    });
  }
  reload() {
    return track("action", "page.reload()", async () => {
      const loaded = new Promise<void>((ok) => this.frame.addEventListener("load", () => ok(), { once: true }));
      this.window.location.reload();
      await loaded;
      await pause(50);
    });
  }
  url() { return this.window.location.href; }
  title() { return this.document.title; }
  /** Runs `fn` in the page, with its window. */
  evaluate<T>(fn: (window: Window) => T): T { return fn(this.window); }
  waitForTimeout(ms: number) { return pause(ms); }
  keyboard = {
    press: (key: string) => track("action", `page.keyboard.press(${JSON.stringify(key)})`, async () => {
      pressIn(this.document.activeElement ?? this.document.body, key);
      await pause(0);
    }),
  };
  locator(selector: string) { return new Locator(this, () => [...this.document.querySelectorAll(selector)], `locator(${JSON.stringify(selector)})`); }
  getByRole(...a: RoleArgs) { return new Locator(this, () => queries(this.document.body).queryAllByRole(...a), `getByRole(${a.map((x) => JSON.stringify(x)).join(", ")})`); }
  getByText(...a: TextArgs) { return new Locator(this, () => queries(this.document.body).queryAllByText(...a), `getByText(${JSON.stringify(String(a[0]))})`); }
  getByLabel(...a: LabelArgs) { return new Locator(this, () => queries(this.document.body).queryAllByLabelText(...a), `getByLabel(${JSON.stringify(String(a[0]))})`); }
  getByPlaceholder(text: string) { return new Locator(this, () => [...this.document.querySelectorAll(`[placeholder]`)].filter((e) => e.getAttribute("placeholder") === text), `getByPlaceholder(${JSON.stringify(text)})`); }
  getByTestId(id: string) { return this.locator(`[data-testid="${CSS.escape(id)}"]`); }
}

/** A key pressed on an element: keydown, then what it does (Enter submits, types into a field), then keyup. */
function pressIn(el: Element, key: string) {
  const [mods, name] = key.includes("+") && key.length > 1 ? [key.split("+").slice(0, -1), key.split("+").pop()!] : [[], key];
  const init = { key: name, bubbles: true, cancelable: true, ctrlKey: mods.includes("Control"), metaKey: mods.includes("Meta"), shiftKey: mods.includes("Shift"), altKey: mods.includes("Alt") };
  const go = el.dispatchEvent(new KeyboardEvent("keydown", init));
  if (go && name === "Enter" && el instanceof HTMLInputElement && el.form) el.form.requestSubmit();
  el.dispatchEvent(new KeyboardEvent("keyup", init));
}

/** Elements found when asked, not before: every action waits for them. */
export class Locator {
  readonly [LOCATOR] = true;
  constructor(readonly page: Page, readonly find: () => Element[], readonly description: string) {}
  toString() { return this.description; }
  all() { return this.find(); }
  first() { return new Locator(this.page, () => this.find().slice(0, 1), `${this.description}.first()`); }
  last() { return new Locator(this.page, () => this.find().slice(-1), `${this.description}.last()`); }
  nth(i: number) { return new Locator(this.page, () => { const a = this.find(); return a[i < 0 ? a.length + i : i] ? [a[i < 0 ? a.length + i : i]] : []; }, `${this.description}.nth(${i})`); }
  filter({ hasText }: { hasText?: string | RegExp }) {
    return new Locator(this.page, () => this.find().filter((e) => (hasText === undefined ? true : typeof hasText === "string" ? (e.textContent ?? "").includes(hasText) : hasText.test(e.textContent ?? ""))), `${this.description}.filter(${String(hasText)})`);
  }
  /** Within these: `row.locator("button")`, `card.getByRole("link")`. */
  locator(selector: string) { return new Locator(this.page, () => this.find().flatMap((e) => [...e.querySelectorAll(selector)]), `${this.description}.locator(${JSON.stringify(selector)})`); }
  getByRole(...a: RoleArgs) { return new Locator(this.page, () => this.find().flatMap((e) => queries(e).queryAllByRole(...a)), `${this.description}.getByRole(${JSON.stringify(a[0])})`); }
  getByText(...a: TextArgs) { return new Locator(this.page, () => this.find().flatMap((e) => queries(e).queryAllByText(...a)), `${this.description}.getByText(${JSON.stringify(String(a[0]))})`); }
  getByLabel(...a: LabelArgs) { return new Locator(this.page, () => this.find().flatMap((e) => queries(e).queryAllByLabelText(...a)), `${this.description}.getByLabel(${JSON.stringify(String(a[0]))})`); }
  count() { return this.find().length; }
  /** The element, once there is one on the page. */
  element(timeout = TIMEOUT): Promise<HTMLElement> {
    return until(() => this.find().find((e) => e.isConnected) as HTMLElement | undefined, () => `${this.description}: nothing found in ${timeout / 1000} s`, timeout);
  }
  private act(name: string, args: unknown[], run: (el: HTMLElement) => Promise<unknown> | unknown) {
    return track("action", `${this.description}.${name}(${args.map((a) => JSON.stringify(a)).join(", ")})`, async () => {
      const el = await this.element();
      await until(() => shown(el), () => `${this.description}: not visible`);
      // Inside an island rendered on the server: acted on once it has hydrated, not before its handlers are there.
      const island = el.closest("sluurp-island");
      if (island) await until(() => island.hasAttribute("data-hydrated") || island.hasAttribute("data-island-error"), () => `${this.description}: its island did not wake`);
      await run(el);
      await pause(0);
    });
  }
  click() { return this.act("click", [], (el) => { el.focus?.(); el.click(); }); }
  dblclick() { return this.act("dblclick", [], (el) => { el.click(); el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true })); }); }
  hover() { return this.act("hover", [], (el) => { el.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })); el.dispatchEvent(new PointerEvent("pointerenter")); el.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })); }); }
  focus() { return this.act("focus", [], (el) => el.focus()); }
  /** Emptied, then written, as typing replaces what was selected. */
  fill(value: string) {
    return this.act("fill", [value], (el) => {
      el.focus();
      const input = el as HTMLInputElement;
      if ("value" in input) {
        const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), "value")?.set;
        set ? set.call(input, value) : (input.value = value);
      } else el.textContent = value;
      el.dispatchEvent(new InputEvent("input", { bubbles: true, data: value, inputType: "insertText" }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }
  press(key: string) { return this.act("press", [key], (el) => { el.focus(); pressIn(el, key); }); }
  check() { return this.act("check", [], (el) => { if (!(el as HTMLInputElement).checked && el.getAttribute("aria-checked") !== "true") el.click(); }); }
  uncheck() { return this.act("uncheck", [], (el) => { if ((el as HTMLInputElement).checked || el.getAttribute("aria-checked") === "true") el.click(); }); }
  async textContent() { return (await this.element()).textContent; }
  async innerText() { return (await this.element()).innerText; }
  async inputValue() { return (await this.element() as HTMLInputElement).value; }
  async getAttribute(name: string) { return (await this.element()).getAttribute(name); }
  async isVisible() { const el = this.find()[0]; return !!el && el.isConnected && shown(el); }
  waitFor({ state = "visible", timeout = TIMEOUT }: { state?: "visible" | "attached" | "hidden" | "detached"; timeout?: number } = {}) {
    return until(() => {
      const el = this.find()[0];
      if (state === "attached") return !!el;
      if (state === "detached") return !el;
      if (state === "hidden") return !el || !shown(el);
      return !!el && shown(el);
    }, () => `${this.description}: not ${state} in ${timeout / 1000} s`, timeout);
  }
}

/** A locator's checks, asked again until they hold (or the time is up), as Playwright's are. */
function locatorMatchers(l: Locator, negated: boolean) {
  const words = (e: Element) => (e.textContent ?? "").replace(/\s+/g, " ").trim();
  const fits = (have: string, want: string | RegExp, whole: boolean) => (typeof want === "string" ? (whole ? have === want : have.includes(want)) : want.test(have));
  const poll = (name: string, args: unknown[], holds: () => boolean, says: () => string, timeout = TIMEOUT) =>
    track("expect", `expect(${l.description})${negated ? ".not" : ""}.${name}(${args.map((a) => (a instanceof RegExp ? String(a) : JSON.stringify(a))).join(", ")})`, () =>
      until(() => holds() !== negated, () => `${negated ? "Expected not: " : "Expected: "}${says()}`, timeout).then(() => undefined));
  const one = () => l.find()[0];
  return {
    toBeVisible: () => poll("toBeVisible", [], () => { const e = one(); return !!e && e.isConnected && shown(e); }, () => `${l.description} visible`),
    toBeHidden: () => poll("toBeHidden", [], () => { const e = one(); return !e || !shown(e); }, () => `${l.description} hidden`),
    toBeAttached: () => poll("toBeAttached", [], () => !!one(), () => `${l.description} on the page`),
    toHaveCount: (n: number) => poll("toHaveCount", [n], () => l.count() === n, () => `${l.description}: ${n}, there are ${l.count()}`),
    toHaveText: (want: string | RegExp | (string | RegExp)[]) => poll("toHaveText", [want], () => {
      const all = l.find().map(words);
      return Array.isArray(want) ? all.length === want.length && want.every((w, i) => fits(all[i], w, true)) : all.length > 0 && fits(all[0], want, true);
    }, () => `${l.description} to say ${JSON.stringify(Array.isArray(want) ? want.map(String) : String(want))}, it says ${JSON.stringify(l.find().map(words))}`),
    toContainText: (want: string | RegExp) => poll("toContainText", [want], () => { const e = one(); return !!e && fits(words(e), want, false); }, () => `${l.description} to contain ${String(want)}, it says ${JSON.stringify(one() ? words(one()!) : null)}`),
    toHaveValue: (want: string | RegExp) => poll("toHaveValue", [want], () => { const e = one() as HTMLInputElement | undefined; return !!e && fits(e.value ?? "", want, true); }, () => `${l.description} with value ${String(want)}, it has ${JSON.stringify((one() as HTMLInputElement | undefined)?.value)}`),
    toHaveAttribute: (name: string, want?: string | RegExp) => poll("toHaveAttribute", want === undefined ? [name] : [name, want], () => { const e = one(); return !!e && e.hasAttribute(name) && (want === undefined || fits(e.getAttribute(name) ?? "", want, true)); }, () => `${l.description} with ${name}${want === undefined ? "" : `=${String(want)}`}`),
    toHaveClass: (name: string) => poll("toHaveClass", [name], () => !!one()?.classList.contains(name), () => `${l.description} with class ${name}`),
    toBeChecked: () => poll("toBeChecked", [], () => { const e = one() as HTMLInputElement | undefined; return !!e && (e.checked === true || e.getAttribute("aria-checked") === "true"); }, () => `${l.description} checked`),
    toBeEnabled: () => poll("toBeEnabled", [], () => { const e = one() as HTMLButtonElement | undefined; return !!e && !e.disabled && e.getAttribute("aria-disabled") !== "true"; }, () => `${l.description} enabled`),
    toBeDisabled: () => poll("toBeDisabled", [], () => { const e = one() as HTMLButtonElement | undefined; return !!e && (e.disabled || e.getAttribute("aria-disabled") === "true"); }, () => `${l.description} disabled`),
    toBeFocused: () => poll("toBeFocused", [], () => { const e = one(); return !!e && e.ownerDocument.activeElement === e; }, () => `${l.description} focused`),
  };
}

/** A page's checks, asked again until they hold. */
function pageMatchers(p: Page, negated: boolean) {
  const poll = (name: string, want: string | RegExp, have: () => string) =>
    track("expect", `expect(page)${negated ? ".not" : ""}.${name}(${String(want)})`, () =>
      until(() => (typeof want === "string" ? have() === want || have().endsWith(want) : want.test(have())) !== negated, () => `${negated ? "Expected not: " : "Expected: "}${name} ${String(want)}, it is ${JSON.stringify(have())}`).then(() => undefined));
  return {
    toHaveURL: (want: string | RegExp) => poll("toHaveURL", want, () => p.url()),
    toHaveTitle: (want: string | RegExp) => poll("toHaveTitle", want, () => p.title()),
  };
}

/** Asked again until `check` passes or the time is up: `await expect.poll(() => count()).toBe(3)`. */
function pollMatchers(ask: () => unknown | Promise<unknown>, timeout = TIMEOUT) {
  const run = (name: string, want: unknown, holds: (v: unknown) => boolean) =>
    track("expect", `expect.poll(…).${name}(${JSON.stringify(want)})`, async () => {
      const end = performance.now() + timeout;
      let last: unknown;
      for (;;) {
        last = await ask();
        if (holds(last)) return;
        if (performance.now() > end) throw new Error(`Expected: ${name} ${JSON.stringify(want)}, it is ${JSON.stringify(last)}`);
        await pause(100);
      }
    });
  return {
    toBe: (want: unknown) => run("toBe", want, (v) => Object.is(v, want)),
    toEqual: (want: unknown) => run("toEqual", want, (v) => same(v, want)),
    toContain: (want: unknown) => run("toContain", want, (v) => (v as any)?.includes?.(want) === true),
    toBeGreaterThan: (want: number) => run("toBeGreaterThan", want, (v) => (v as number) > want),
  };
}
