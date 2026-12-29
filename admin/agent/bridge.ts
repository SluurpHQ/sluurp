/**
 * The admin's tools for outside agents (Claude Code, Cursor…) through Sluurp's MCP server, and a person's hands
 * on a screen's frames as tools. Screens with more (the Storyboard, Hawkeye) offer theirs while they are open.
 */
import { api } from "../session";
import { tr } from "../i18n";
import * as hands from "./hands";

export type Tool = { name: string; description: string; input: Record<string, unknown>; run: (input: any) => unknown };
import { obj, str } from "./schema";
export { obj, str };
export const num = (description: string) => ({ type: "number", description });
/** Which element, in which frame: a CSS selector, its words, or a point. */
export const TARGET = { frame: num("The frame's id (list_frames); the first if left out"), selector: str("A CSS selector"), text: str("Words the element shows"), nth: num("Which of several, from 0"), x: num("Left, in the frame's pixels"), y: num("Top, in the frame's pixels") };

/**
 * Outside agents (Claude Code, Cursor…) through Sluurp's MCP server: one connection for the admin, opened at
 * sign-in (`startBridge`); the server hands it the calls for the tools the admin offers now, and takes back
 * what they came to. Each screen offers its own while it is open (`offerTools`): the Storyboard's, Hawkeye's;
 * the admin's own (any screen, any API call) are always there.
 */
const offered = new Map<string, Tool[]>();
let tellTools = () => {};
/** Every tool offered now: the admin's own and the open screen's (later ones win by name). */
export const toolsNow = () => {
  const byName = new Map<string, Tool>();
  for (const set of offered.values()) for (const t of set) byName.set(t.name, t);
  return [...byName.values()];
};
/** Offer these tools while a screen is open; withdrawn by the returned function. */
export function offerTools(key: string, tools: Tool[]): () => void {
  offered.set(key, tools);
  tellTools();
  return () => { if (offered.get(key) === tools) { offered.delete(key); tellTools(); } };
}

/** A picture of a frame, for an outside agent (it is given to it as an image). */
export const SCREENSHOT: Tool = { name: "screenshot", description: "A picture of a frame as it is drawn now (PNG); frame \"admin\" for the admin's own page. scale 0.25 to 2.", input: obj({ frame: { description: "The frame's id (list_frames), or \"admin\"; the first frame if left out" }, scale: num("1 is the frame's own size") }), run: (i) => hands.screenshot(i) };

/** A person's hands on a screen's frames, as tools: for any screen that has frames (the Storyboard, Hawkeye). */
export const handTools = (): Tool[] => [
    { name: "press", description: "Press (click) an element in a frame, as a person does: by CSS selector, by the words it shows, or at x,y. double for a double-click, right for the context menu. frame \"admin\" for the admin's own page.", input: obj(TARGET), run: (i) => hands.press(i) },
    { name: "hover", description: "Point at an element in a frame (its hover look, a tooltip).", input: obj(TARGET), run: (i) => hands.hover(i) },
    { name: "type_text", description: "Type into a field in a frame, a key at a time (clear first with clear).", input: obj({ ...TARGET, text_to_type: str("What to type"), clear: { type: "boolean" } }, ["text_to_type"]), run: (i) => hands.type(i) },
    { name: "press_key", description: "Press a key in a frame, on what has the focus: Enter, Escape, Tab, ArrowDown…", input: obj({ frame: num("The frame's id; the first if left out"), key: str("The key"), shift: { type: "boolean" }, ctrl: { type: "boolean" }, alt: { type: "boolean" }, meta: { type: "boolean" } }, ["key"]), run: (i) => hands.key(i) },
    { name: "drag", description: "Drag an element in a frame: to another element, or by dx, dy pixels.", input: obj({ frame: num("The frame's id"), from: obj(TARGET), to: obj(TARGET), dx: num("Pixels right"), dy: num("Pixels down"), steps: num("Moves on the way") }, ["from"]), run: (i) => hands.drag(i) },
    { name: "scroll", description: "Scroll a frame's page, or an element in it, by dx, dy.", input: obj({ ...TARGET, dx: num("Right"), dy: num("Down") }), run: (i) => hands.scroll(i) },
    { name: "inspect", description: "An element looked at closely, as the browser's inspector shows it: its component, classes, attributes, box, computed style and words.", input: obj(TARGET), run: (i) => hands.inspect(i) },
    SCREENSHOT,
];

/** An outside agent at work, said in a pill at the foot of the admin while it calls, gone a moment after. */
let pill: HTMLElement | null = null, pillTimer = 0;
const working = (tool: string) => {
  if (!pill) {
    pill = document.createElement("div");
    pill.setAttribute("role", "status");
    pill.className = "pointer-events-none fixed bottom-4 left-1/2 z-[2147483646] -translate-x-1/2 rounded-full border bg-popover px-3 py-1.5 text-xs text-popover-foreground shadow-md";
    document.body.append(pill);
  }
  pill.textContent = tr("Agent: {0}").replace("{0}", tool.replace(/_/g, " "));
  pill.style.display = "";
  clearTimeout(pillTimer);
  pillTimer = setTimeout(() => { if (pill) pill.style.display = "none"; }, 2500) as unknown as number;
};

/** Open the admin's connection to the MCP server, once signed in; ended by the returned function. */
export function startBridge(): () => void {
  const stop = new AbortController();
  const headers = () => ({ Authorization: api().authStore?.token ?? "" });
  const say = (id: number, text: string) => fetch(`/_/mcp-bridge/answer/${id}`, { method: "POST", headers: headers(), body: text }).catch(() => {});
  let open = false;
  // This tab's number with the server, said on the connection's first line: its tools are its own.
  let me = 0;
  tellTools = () => {
    if (!open || !me) return;
    fetch(`/_/mcp-bridge/tools?bridge=${me}`, { method: "POST", headers: { ...headers(), "Content-Type": "application/json" }, body: JSON.stringify(toolsNow().map((t) => ({ name: t.name, description: t.description, inputSchema: t.input }))) }).catch(() => {});
  };
  const listen = async () => {
    while (!stop.signal.aborted) {
      try {
        const r = await fetch("/_/mcp-bridge", { headers: { ...headers(), Accept: "application/x-ndjson" }, signal: stop.signal });
        if (!r.ok || !r.body) throw new Error(String(r.status));
        open = true;
        me = 0;
        const reader = r.body.pipeThrough(new TextDecoderStream()).getReader();
        let rest = "";
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          rest += value;
          const lines = rest.split("\n");
          rest = lines.pop() ?? "";
          for (const line of lines) {
            const call = line ? JSON.parse(line) : null;
            if (call?.ready && call.bridge) {
              me = call.bridge;
              tellTools();
            }
            if (!call?.name) continue;
            const tool = toolsNow().find((t) => t.name === call.name);
            working(call.name);
            Promise.resolve()
              .then(() => (tool ? tool.run(call.input ?? {}) : `no tool called ${call.name} here now (open the screen it belongs to)`))
              // A picture goes as it is (the server gives it to the agent as an image); anything else, readable.
              .then((out) => say(call.id, typeof out === "string" ? out : (out as { image?: string })?.image ? JSON.stringify(out) : JSON.stringify(out, null, 1)))
              .catch((e) => say(call.id, `failed: ${e?.message ?? e}`));
          }
        }
      } catch {
        if (stop.signal.aborted) return;
      }
      open = false;
      // Gone (the server restarted, the network blinked): again in a moment.
      await new Promise((ok) => setTimeout(ok, 3000));
    }
  };
  // One tab at a time holds it: each held its own, they pushed each other off the server in turn, and their
  // open requests used up the browser's six connections to the host, so screens stopped loading.
  const locks = (navigator as Navigator & { locks?: { request: (name: string, opts: { signal: AbortSignal }, fn: () => Promise<void>) => Promise<void> } }).locks;
  if (locks) locks.request("sluurp-mcp-bridge", { signal: stop.signal }, () => listen()).catch(() => {});
  else listen();
  return () => stop.abort();
}
