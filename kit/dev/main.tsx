import { createRoot } from "react-dom/client";
import { Render } from "./render";
import { Home } from "./home";

/** The stylesheet Updraft builds for what the kit's files use, in once loaded, the one before it taken off then. */
const style = () =>
  new Promise<void>((done) => {
    const old = document.querySelector<HTMLLinkElement>("link[data-updraft]");
    const next = Object.assign(document.createElement("link"), { rel: "stylesheet", href: `/kit.css?${Date.now()}` });
    next.dataset.updraft = "";
    next.onload = next.onerror = () => (old?.remove(), done());
    document.head.append(next);
  });

// In a build (agency.sluurp.org) there is no hot reload: one root, and the stylesheets as files.
const kept: { root?: ReturnType<typeof createRoot> } = import.meta.hot ? import.meta.hot.data : {};
if (!kept.root) await style();
const root = (kept.root ??= createRoot(document.getElementById("root")!));
// ?showcase (or ?render): one site or page, bare. Otherwise: the agency landing.
const show = () => root.render(/[?&](render|showcase)\b/.test(location.search) ? <Render /> : <Home />);
show();

if (import.meta.hot) {
  // After each hot update: a class just written is styled.
  import.meta.hot.on("bun:afterUpdate", style);
  // An update to any page, story or site stops here and is drawn again in place, the root and its state kept: without
  // accepting, it would travel up past this module and Bun would reload the whole page.
  import.meta.hot.accept();
}
