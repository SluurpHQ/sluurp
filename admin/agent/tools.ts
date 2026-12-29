/**
 * The admin's own tools for outside agents, there on every screen: which screens there are, opening one,
 * reading what it shows, the admin's API (anything the screens do, an agent can), and a person's hands on the
 * page (frame "admin"). Screens with more (the Storyboard, Hawkeye) add theirs while they are open.
 */
import { api, collections } from "../session";
import { where } from "../route";
import { PLATFORM } from "../screens";
import { extensions, screensOf, titleOf } from "../extensions";
import { handTools, offerTools, startBridge, type Tool } from "./bridge";

/** The screen open now, by its id; a collection by its name. */
const open = () => (where.peek().id === "collections" ? where.peek().detail ?? "collections" : where.peek().id);

const obj = (properties: Record<string, unknown> = {}, required: string[] = []) => ({ type: "object", properties, required });
const str = (description: string) => ({ type: "string", description });

const tools: Tool[] = [
  { name: "admin_screens", description: "The admin's screens (id and name) and the app's collections, and which is open now.", input: obj(), run: () => JSON.stringify({ open: open(), screens: [...PLATFORM.map((s) => ({ id: s.id, name: s.label() })), ...screensOf(extensions.peek()).map((e) => ({ id: e.name, name: titleOf(e) }))], collections: collections.peek().map((c) => c.name) }, null, 1) },
  { name: "open_admin_screen", description: "Open an admin screen by its id (admin_screens): system, logs, ai, components (the Storyboard), birds-eye… or a collection by its name. Its own tools come with it.", input: obj({ id: str("The screen's id, or a collection's name") }, ["id"]), run: async (i) => {
    const id = String(i.id);
    const isCollection = collections.peek().some((c) => c.name === id);
    location.hash = isCollection ? `#/collections/${id}` : `#/${id}`;
    await new Promise((r) => setTimeout(r, 600));
    return `open: ${open()}`;
  } },
  { name: "check_page", description: "A page of the app looked at as a person would, at a phone's width (390) and a desktop's (1280), and said in words: errors it threw, whether it is wider than the screen, its headings and buttons, and what designer-eye finds wrong (must, then should). Check a page after writing it, instead of a screenshot.", input: obj({ path: str("The page's address in the app, e.g. /clinic"), widths: { type: "array", items: { type: "number" }, description: "Widths to look at (default 390 and 1280)" } }, ["path"]), run: async (i) => {
    const widths = (Array.isArray(i.widths) && i.widths.length ? i.widths : [390, 1280]).map(Number);
    const out: string[] = [];
    for (const w of widths) {
      const frame = document.createElement("iframe");
      frame.style.cssText = `position:fixed;left:-30000px;top:0;width:${w}px;height:900px;border:0;visibility:hidden`;
      const errors: string[] = [];
      frame.src = String(i.path);
      document.body.append(frame);
      await new Promise<void>((done) => {
        frame.onload = () => done();
        setTimeout(done, 10000);
      });
      const win = frame.contentWindow as (Window & typeof globalThis) | null;
      // Not the browser's note that a size changed while being measured: no error of the page's.
      win?.addEventListener("error", (e) => { if (!/^ResizeObserver loop/.test(String(e.message))) errors.push(String(e.message)); });
      win?.addEventListener("unhandledrejection", (e) => errors.push(String((e as PromiseRejectionEvent).reason)));
      // Down the page and back, so what comes in on scroll has come.
      const doc = frame.contentDocument!;
      for (let y = 0; y < doc.documentElement.scrollHeight; y += 700) {
        win?.scrollTo(0, y);
        await new Promise((r) => setTimeout(r, 80));
      }
      win?.scrollTo(0, 0);
      await new Promise((r) => setTimeout(r, 1500));
      const wide = doc.documentElement.scrollWidth > w + 1;
      const heads = [...doc.querySelectorAll("h1, h2")].map((h) => (h as HTMLElement).innerText.trim()).filter(Boolean).slice(0, 8);
      const buttons = [...doc.querySelectorAll("button, a[href]")].map((b) => (b as HTMLElement).innerText.trim()).filter(Boolean).slice(0, 10);
      let found: string[] = [];
      try {
        // designer-eye loaded in the page itself: its styles, its window, its own names for things.
        const eye = await (win as unknown as { eval(code: string): Promise<{ review(el: Element, o: { json: boolean }): unknown[]; contrastCheck(el: Element): unknown[] }> }).eval("import(\"/sluurp-measure.js\")");
        const issues = ([...(eye.contrastCheck(doc.body) ?? []), ...(eye.review(doc.body, { json: true }) ?? [])] as Record<string, unknown>[]).sort((a, b) => Number(b.severity ?? 0) - Number(a.severity ?? 0));
        found = issues.slice(0, 10).map((x) => `${x.level ?? x.severity ?? ""} ${x.text ?? x.message ?? JSON.stringify(x)}`.trim());
      } catch (e) {
        found = [`designer-eye could not look: ${(e as Error).message}`];
      }
      out.push(`At ${w}px: ${errors.length ? `errors: ${errors.join("; ")}` : "no errors"}; ${wide ? `WIDER than the screen (${doc.documentElement.scrollWidth}px)` : "fits"}.\n  headings: ${heads.join(" | ") || "none"}\n  links and buttons: ${buttons.join(" | ") || "none"}\n  designer-eye: ${found.length ? "\n    " + found.join("\n    ") : "nothing wrong"}`);
      frame.remove();
    }
    return out.join("\n");
  } },
  { name: "read_admin_page", description: "What the admin's page shows now, as text (headings, labels, values, buttons), for the open screen.", input: obj(), run: () => {
    const main = document.querySelector("main") ?? document.body;
    return (main as HTMLElement).innerText.replace(/\n{3,}/g, "\n\n").slice(0, 20000);
  } },
  { name: "admin_api", description: "Call the admin's API as this superuser, as its screens do: GET /collections, GET /collections/{name}/records?perPage=20, PATCH /collections/{name}/records/{id}, GET /ai, GET /admin/live… The path is after /api. Answers the response's text (cut at 20 000 characters).", input: obj({ method: str("GET, POST, PATCH, PUT, DELETE"), path: str("After /api, e.g. /collections"), body: { type: "object", description: "A JSON body" } }, ["path"]), run: async (i) => {
    const method = String(i.method ?? "GET").toUpperCase();
    const r = await fetch(`/api${String(i.path).startsWith("/") ? "" : "/"}${i.path}`, {
      method,
      headers: { Authorization: api().authStore?.token ?? "", ...(i.body ? { "Content-Type": "application/json" } : {}) },
      body: i.body && method !== "GET" ? JSON.stringify(i.body) : undefined,
    });
    const text = await r.text();
    return `${r.status} ${r.statusText}\n${text.slice(0, 20000)}`;
  } },
  { name: "translations_missing", description: "The app's words still to translate: each key missing in some language, with its text in the languages that have it (to translate from) and the languages it lacks. `locale` keeps those missing in one language; `limit` how many (100). Then write them with translate.", input: obj({ locale: str("Only keys missing in this language, e.g. fr"), limit: { type: "number", description: "How many keys, 100 by default" } }), run: async (i) => {
    const r = await fetch("/api/i18n", { headers: { Authorization: api().authStore?.token ?? "" } });
    if (!r.ok) return `${r.status}: ${await r.text()}`;
    const table = (await r.json()).table as Record<string, any>;
    const locales: string[] = Array.isArray(table.locales) ? table.locales : [];
    const want = i.locale ? [String(i.locale)] : locales;
    const out: { key: string; have: Record<string, string>; missing: string[] }[] = [];
    let total = 0;
    for (const [key, entry] of Object.entries(table)) {
      if (key === "locales" || !entry || typeof entry !== "object") continue;
      const missing = want.filter((l) => !entry[l]);
      if (!missing.length) continue;
      total++;
      if (out.length < Number(i.limit ?? 100)) out.push({ key, have: Object.fromEntries(Object.entries(entry).filter(([, v]) => v)) as Record<string, string>, missing });
    }
    return `${total} keys missing in ${want.join(", ") || "no language"}${total > out.length ? ` (the first ${out.length})` : ""}:\n${JSON.stringify(out, null, 1)}`;
  } },
  { name: "translate", description: "Write translations as drafts, in a session named `session` (\"Translated by an agent\" unless said; made if there is no open one). Nobody sees them until a person applies the session in Translations, where they are reviewed. `entries`: [{ key, locale, text }].", input: obj({ entries: { type: "array", items: obj({ key: str("The key"), locale: str("e.g. fr"), text: str("The translation") }, ["key", "locale", "text"]) }, session: str("The session's name") }, ["entries"]), run: async (i) => {
    const headers = { Authorization: api().authStore?.token ?? "", "Content-Type": "application/json" };
    const name = String(i.session ?? "Translated by an agent");
    const list = await fetch("/api/i18n/sessions", { headers });
    if (!list.ok) return `${list.status}: ${await list.text()}`;
    let id = ((await list.json()).items as any[]).find((x) => x.name === name && x.status === "open")?.id as string | undefined;
    if (!id) {
      const made = await fetch("/api/i18n/sessions", { method: "POST", headers, body: JSON.stringify({ name }) });
      if (!made.ok) return `${made.status}: ${await made.text()}`;
      id = (await made.json()).id;
    }
    const failed: string[] = [];
    let written = 0;
    for (const e of (i.entries ?? []) as { key: string; locale: string; text: string }[]) {
      const r = await fetch("/api/i18n/entries", { method: "PUT", headers, body: JSON.stringify({ session: id, key: e.key, locale: e.locale, text: e.text }) });
      if (r.ok) written++;
      else failed.push(`${e.key} (${e.locale}): ${r.status} ${(await r.text()).slice(0, 120)}`);
    }
    return `${written} drafts written in the session "${name}"; a person applies it in Translations to publish them.${failed.length ? `\nNot written:\n${failed.join("\n")}` : ""}`;
  } },
  ...handTools(),
];

/** Signed in: the connection opened, the admin's tools offered. */
let started = false;
export function startAgents() {
  if (started) return;
  started = true;
  offerTools("admin", tools);
  // Each screen's and each extension's own, named for where they are from; there whether it is open or not.
  const named = (from: string, list: Tool[] = []) => list.map((t) => ({ ...t, name: `${from}_${t.name}`.replace(/[^\w-]/g, "_") }));
  offerTools("screens", [...PLATFORM.flatMap((s) => named(s.id, s.tools)), ...extensions.peek().flatMap((e) => named(e.name, e.module.tools))]);
  stopBridge = startBridge();
}
let stopBridge: (() => void) | null = null;

// A hot update: the old bridge closed (it would answer with the old tools), this one opened in its place.
// Bun wants `import.meta.hot.dispose` called as it is written, never through `?.`.
if (import.meta.hot) {
  import.meta.hot.dispose((data) => {
    data.agents = started;
    stopBridge?.();
  });
  if (import.meta.hot.data.agents) startAgents();
}
