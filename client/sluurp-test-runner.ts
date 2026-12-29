/**
 * An app's tests, run in this page: each test file imported, its tests
 * declared with `test()` collected, then each run with a fresh frame of the
 * app as its `page`. What happened, step by step, is told as it goes.
 */
import { api as apiAt, Page, people, record, testsOf, type Fixtures, type Step, type TestCase } from "sluurp/test";

export interface TestResult {
  file: string;
  title: string[];
  status: "passed" | "failed" | "skipped";
  error?: string;
  ms: number;
  steps: Step[];
  /** The requests the server refused while it ran: what was asked and what it said. */
  refused?: { method: string; path: string; status: number; message: string }[];
}

const TIMEOUT = 30_000;

/** Hooks that apply to a test: declared at its level or above. */
const within = (hookPath: string[], title: string[]) => hookPath.every((p, i) => title[i] === p);

/** The tests each file declares, by title, without running them. */
export async function listTests(files: string[]): Promise<Record<string, string[][]>> {
  const stamp = Date.now();
  const out: Record<string, string[][]> = {};
  for (const file of files) {
    try {
      out[file] = (await testsOf(() => import(/* @vite-ignore */ `/${file}?t=${stamp}`))).tests.map((t) => t.title);
    } catch {
      out[file] = [];
    }
  }
  return out;
}

/**
 * Runs `files` (paths in the app: `tests/notes.test.tsx`), telling each result
 * as it comes. `host` holds the frames, where they can be seen; `token` is the
 * superuser's, for `admin`; `grep` keeps the tests whose title has it.
 */
export async function runTests(
  files: string[],
  { host, token, told, grep = "", stop = () => false, width = 1024, height = 768, paged = () => {}, counted = () => {}, stepped = () => {}, titles }: {
    host: HTMLElement; token: string; told: (r: TestResult) => void; grep?: string; stop?: () => boolean; width?: number; height?: number;
    /** Whether the test running has a page of the app to see: one that only calls the API has none. */
    paged?: (shown: boolean) => void;
    /** How many tests each file will run, told once they are all read. */
    counted?: (perFile: Record<string, number>) => void;
    /** Only these tests, by file and title (`a › b`): failed ones run again. */
    titles?: Record<string, string[]>;
    /** The test running and its steps so far, as each is taken. */
    stepped?: (r: TestResult) => void;
  },
) {
  const base = location.origin + "/";
  const stamp = Date.now();
  const loaded: { file: string; reg: Awaited<ReturnType<typeof testsOf>> }[] = [];
  for (const file of files) {
    try {
      loaded.push({ file, reg: await testsOf(() => import(/* @vite-ignore */ `/${file}?t=${stamp}`)) });
    } catch (e) {
      told({ file, title: ["(the file)"], status: "failed", error: `does not load: ${String((e as Error)?.message ?? e)}`, ms: 0, steps: [] });
    }
  }
  const anyOnly = loaded.some((l) => l.reg.tests.some((t) => t.only));
  // The filter keeps a test by its title or its file's path.
  const pick = (file: string, tests: TestCase[]) =>
    tests.filter((t) => (!anyOnly || t.only) && (!grep || `${file} ${t.title.join(" › ")}`.toLowerCase().includes(grep.toLowerCase()))
      && (!titles || (titles[file] ?? []).includes(t.title.join(" › "))));
  counted(Object.fromEntries(loaded.map(({ file, reg }) => [file, pick(file, reg.tests).length])));
  // The API the tests call goes to a project of the run's own, so what they make is gone with it; a page of the
  // app in a frame still shows the app's own data.
  const scratch = await sandbox(base, token);
  const project = scratch?.project ?? "";
  const as = scratch?.token ?? token;
  const person = people(base, apiAt(base, as, project), project);
  const fixtures = (page: Page): Fixtures => ({ page, request: apiAt(base, "", project), admin: apiAt(base, as, project), person });
  try {
    await runAll();
  } finally {
    if (project) await fetch(`/api/projects/${project}`, { method: "DELETE", headers: { Authorization: token } }).catch(() => {});
  }

  async function runAll() {
  for (const { file, reg } of loaded) {
    const chosen = pick(file, reg.tests);
    if (!chosen.length) continue;
    const frame = () => {
      const iframe = document.createElement("iframe");
      iframe.style.cssText = "display:block;width:100%;height:100%;border:0;background:white";
      // Shown once the test opens a page in it.
      paged(false);
      iframe.addEventListener("load", () => {
        if (iframe.contentWindow?.location.href !== "about:blank") paged(true);
      });
      host.replaceChildren(iframe);
      return new Page(iframe, base);
    };
    let page = frame();
    for (const h of reg.beforeAll) await h.body(fixtures(page));
    for (const t of chosen) {
      if (stop()) return;
      if (t.skip) {
        told({ file, title: t.title, status: "skipped", ms: 0, steps: [] });
        continue;
      }
      page = frame();
      const f = fixtures(page);
      const at = performance.now();
      const refused: NonNullable<TestResult["refused"]> = [];
      const fetch0 = window.fetch;
      window.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
        const r = await fetch0(input, init);
        if (r.status >= 400) {
          const url = new URL(typeof input === "string" || input instanceof URL ? input : input.url, location.href);
          const body = await r.clone().json().catch(() => null);
          refused.push({ method: (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase(), path: url.pathname + url.search, status: r.status, message: body?.message ?? "" });
        }
        return r;
      }) as typeof fetch;
      const run = record(async () => {
        for (const h of reg.beforeEach.filter((h) => within(h.path, t.title))) await h.body(f);
        try {
          await t.body(f);
        } finally {
          for (const h of reg.afterEach.filter((h) => within(h.path, t.title))) await h.body(f);
        }
      }, { onChange: (steps) => stepped({ file, title: t.title, status: "running" as TestResult["status"], ms: performance.now() - at, steps }) });
      let timer = 0;
      const outcome = await Promise.race([
        run.done,
        new Promise<null>((ok) => (timer = window.setTimeout(() => ok(null), t.timeout ?? TIMEOUT))),
      ]).finally(() => {
        clearTimeout(timer);
        window.fetch = fetch0;
      });
      const ms = performance.now() - at;
      if (!outcome) {
        told({ file, title: t.title, status: "failed", error: `no answer in ${(t.timeout ?? TIMEOUT) / 1000} s`, ms, steps: [], refused });
        continue;
      }
      // A check not awaited fails a moment later: waited for, so it still counts.
      await new Promise((r) => setTimeout(r, 0));
      const failed = outcome.steps.find((s) => s.status === "fail");
      told({ file, title: t.title, status: failed || !outcome.passed ? "failed" : "passed", error: failed ? `${failed.call}: ${failed.error ?? ""}` : undefined, ms, steps: outcome.steps, refused });
    }
    for (const h of reg.afterAll) await h.body(fixtures(page));
  }
  }
}

/** A project for this run and its administrator signed in; null where the address is bound to an app's project. */
async function sandbox(base: string, token: string): Promise<{ project: string; token: string } | null> {
  const made = await fetch("/api/admin/tests/scratch", { method: "POST", headers: { Authorization: token } });
  if (!made.ok) return null;
  const { project, email, password } = await made.json();
  const signed = await apiAt(base, "", project).post("/api/collections/_superusers/auth-with-password", { data: { identity: email, password } });
  if (!signed.ok) return null;
  return { project, token: (await signed.json()).token };
}

export type { TestCase };

/**
 * This page as the runner for an admin in another bundle (the React admin's Tests screen, which frames
 * `/_/test-runner`): told what to do by message, it answers by message, the app's frames drawn in its own body.
 *
 *   { type: "list" }                                    → { type: "listed", files, titles }
 *   { type: "run", files, token, grep?, titles? }       → counted, paged, stepped, told… then { type: "done" }
 *   { type: "stop" }
 *   { type: "source", id, url, line, column, message }  → { type: "source", id, frame }: the code around a line
 */
export function serveRunner() {
  let stopping = false;
  const say = (m: Record<string, unknown>) => parent.postMessage({ sluurpTests: true, ...m }, location.origin);
  // A step may hold the element it was about: not something a message can carry.
  const plain = (r: TestResult) => ({ ...r, steps: r.steps.map(({ el: _, ...s }) => s) });
  addEventListener("message", async (e: MessageEvent) => {
    if (e.origin !== location.origin || e.source !== parent || !e.data?.sluurpTests) return;
    const m = e.data;
    if (m.type === "stop") stopping = true;
    if (m.type === "source") {
      const frame = (globalThis as { __sluurpCodeFrame?: (u: string, l: number, c: number, msg: string) => Promise<unknown> }).__sluurpCodeFrame;
      say({ type: "source", id: m.id, frame: frame ? await frame(m.url, m.line, m.column, m.message ?? "").catch(() => null) : null });
    }
    if (m.type === "list") {
      const r = await fetch("/_/tests", { headers: { Authorization: m.token ?? "" } }).catch(() => null);
      const files: string[] = r?.ok ? (await r.json()).files : [];
      say({ type: "listed", files, titles: await listTests(files) });
    }
    if (m.type === "run") {
      stopping = false;
      document.body.style.cssText = "margin:0;height:100vh";
      try {
        await runTests(m.files, {
          host: document.body, token: m.token, grep: m.grep ?? "", titles: m.titles, stop: () => stopping,
          paged: (shown) => say({ type: "paged", shown }),
          counted: (perFile) => say({ type: "counted", perFile }),
          stepped: (r) => say({ type: "stepped", result: plain(r) }),
          told: (r) => say({ type: "told", result: plain(r) }),
        });
      } catch (err) {
        say({ type: "failed", message: String((err as Error)?.message ?? err) });
      }
      say({ type: "done" });
    }
  });
  say({ type: "ready" });
}
