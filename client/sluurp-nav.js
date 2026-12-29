/**
 * Client-side navigation with partial updates.
 *
 * Mark a region as navigable and name the parts that change:
 *
 *     <body sluurp-nav>
 *       <nav>…links…</nav>
 *       <main sluurp-partial="content">…the page…</main>
 *     </body>
 *
 * A click on a same-origin link inside the region fetches the target page,
 * takes the `sluurp-partial` regions out of it, and merges them into the ones
 * already on screen. The rest of the document — the header, the navigation,
 * any island outside a partial — is never touched.
 *
 * # What this buys, and what it does not
 *
 * It is not about speed of the request: the server does the same work either
 * way. It is about what survives it. A full navigation throws away every
 * island's state, the scroll position of a sidebar, an open menu, a half-typed
 * comment. A partial swap keeps all of it, because those nodes are never
 * replaced.
 *
 * So the rule for an author is simple: **an island inside a partial is
 * replaced when that partial changes; an island outside one survives.** Put a
 * media player or a long form outside the partial and it plays or keeps its
 * text across navigation.
 *
 * # Degrading
 *
 * Everything here is an enhancement over links that already work. A failed
 * fetch, a non-HTML response, a cross-origin target, a modified click, a
 * download — each falls back to letting the browser do what it would have
 * done. There is no state in which a link stops working because this file is
 * loaded.
 *
 * # View transitions
 *
 * Add `sluurp-view-transition` and the swap runs inside
 * `document.startViewTransition`, so the browser animates between the two
 * states. Where the API is missing, the swap happens plainly.
 */

import { morph } from "./sluurp-live.js";

const NAV_ATTRIBUTE = "sluurp-nav";
const PARTIAL_ATTRIBUTE = "sluurp-partial";
const TRANSITION_ATTRIBUTE = "sluurp-view-transition";

/** Marks the element that started a navigation, and the regions in flight. */
const LOADING_ATTRIBUTE = "data-loading";

/** Scroll positions, so going back returns to where the reader was. */
const scrollPositions = new Map();
/** The page's scroller, when it is not the window: an element marked sluurp-scroll (a layout whose header stays put). */
const scroller = () => document.querySelector("[sluurp-scroll]");

/** Abort an in-flight navigation when a newer one starts. */
let inFlight = null;

/**
 * Whether this element is inside a region that opted in.
 *
 * `sluurp-nav="false"` on anything between turns it back off, so a widget that
 * needs real navigation can say so without the page giving it up everywhere.
 */
function navigable(element) {
  const region = element.closest(`[${NAV_ATTRIBUTE}]`);
  if (!region) return false;
  const off = element.closest(`[${NAV_ATTRIBUTE}="false"]`);
  // The nearer of the two wins, which `closest` decides by depth.
  return !(off && region.contains(off));
}

/** Clicks this file must not take over, because the browser means them. */
function ordinaryClick(event, link) {
  if (event.defaultPrevented || event.button !== 0) return true;
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return true;
  if (link.target && link.target !== "_self") return true;
  if (link.hasAttribute("download")) return true;
  if (link.getAttribute("rel")?.includes("external")) return true;

  const url = new URL(link.href, location.href);
  if (url.origin !== location.origin) return true;
  // A pure fragment is the browser's job, and it does it better.
  if (url.pathname === location.pathname && url.search === location.search && url.hash) {
    return true;
  }
  return false;
}

/* ------------------------------------------------------------ preloading */

// A page fetched on the way to a click: the pointer resting on its link, a
// finger touching it, the keyboard focusing it. The click then has it at once.
const PRELOADED = new Map();
const FRESH_MS = 10_000;

const read = async (response) => ({
  type: response.headers.get("content-type") ?? "",
  text: await response.text(),
  url: response.url,
  // Where the address bar should say we are: a form action's page, not its `?_action=`.
  at: response.headers.get("x-sluurp-url"),
});

function preloadable(link) {
  if (!link || !navigable(link) || link.dataset.preload === "false") return false;
  if (navigator.connection?.saveData) return false;
  if (link.target && link.target !== "_self") return false;
  if (link.hasAttribute("download") || link.getAttribute("rel")?.includes("external")) return false;
  const url = new URL(link.getAttribute(PARTIAL_ATTRIBUTE) ?? link.href, location.href);
  if (url.origin !== location.origin) return false;
  return !(url.pathname === location.pathname && url.search === location.search);
}

function preload(link) {
  if (!preloadable(link)) return;
  const url = new URL(link.getAttribute(PARTIAL_ATTRIBUTE) ?? link.href, location.href).href;
  const had = PRELOADED.get(url);
  if (had && Date.now() - had.at < FRESH_MS) return;
  const answer = fetch(url, { headers: { "X-Sluurp-Partial": "1" }, credentials: "same-origin" })
    .then(read)
    .then((got) => {
      // Its scripts too, so the page's code is here when it is.
      const page = new DOMParser().parseFromString(got.text, "text/html");
      for (const script of page.querySelectorAll('script[type="module"][src]')) {
        const href = new URL(script.getAttribute("src"), got.url || url).href;
        if (document.querySelector(`link[rel="modulepreload"][href="${CSS.escape(href)}"]`)) continue;
        const hint = document.createElement("link");
        hint.rel = "modulepreload";
        hint.href = href;
        document.head.append(hint);
      }
      return got;
    });
  answer.catch(() => PRELOADED.delete(url));
  PRELOADED.set(url, { at: Date.now(), answer });
}

/** The preloaded answer for `url`, once, while it is fresh. */
function preloaded(url) {
  const href = new URL(url, location.href).href;
  const had = PRELOADED.get(href);
  PRELOADED.delete(href);
  return had && Date.now() - had.at < FRESH_MS ? had.answer : null;
}

let resting = null;
document.addEventListener("pointerover", (event) => {
  if (event.pointerType !== "mouse") return;
  const link = event.target.closest?.("a[href]");
  if (!link) return;
  clearTimeout(resting);
  // Passing over on the way somewhere else is not intent; resting is.
  resting = setTimeout(() => preload(link), 65);
});
document.addEventListener("pointerout", () => clearTimeout(resting));
document.addEventListener("touchstart", (event) => preload(event.target.closest?.("a[href]")), { passive: true });
document.addEventListener("focusin", (event) => preload(event.target.closest?.("a[href]")));

document.addEventListener("click", (event) => {
  const link = event.target.closest?.("a[href]");
  if (!link || !navigable(link)) return;
  if (ordinaryClick(event, link)) return;

  event.preventDefault();
  // `sluurp-partial` on a link fetches somewhere other than where it points,
  // so a link can update a region without the address bar claiming otherwise.
  const from = link.getAttribute(PARTIAL_ATTRIBUTE) ?? link.href;
  navigate(from, { push: link.href, source: link });
});

document.addEventListener("submit", (event) => {
  const form = event.target;
  if (!navigable(form) || event.defaultPrevented) return;

  const action = new URL(form.getAttribute("action") ?? location.href, location.href);
  if (action.origin !== location.origin) return;

  const method = (form.getAttribute("method") ?? "get").toLowerCase();
  const submitter = event.submitter;
  const data = new FormData(form, submitter);

  event.preventDefault();
  if (method === "get") {
    // A GET form is a link with fields: the query belongs in the URL, where it
    // can be bookmarked and gone back to.
    action.search = new URLSearchParams(data).toString();
    navigate(action.href, { push: action.href, source: submitter ?? form });
  } else {
    navigate(action.href, {
      method,
      body: data,
      push: action.href,
      source: submitter ?? form,
    });
  }
});

// The page on screen, without its fragment: a jump to a heading on it is not another page.
let shown = location.pathname + location.search;
addEventListener("popstate", () => {
  // Only the fragment changed (a link to a heading here, or back from one): the browser scrolls,
  // and nothing is fetched or swapped, so the page's islands stay as they are.
  if (location.pathname + location.search === shown) {
    if (location.hash) document.getElementById(decodeURIComponent(location.hash.slice(1)))?.scrollIntoView();
    return;
  }
  // The browser has already changed the URL; the page has to catch up, and
  // must not push another entry for it.
  navigate(location.href, { push: null, restore: true });
});

/**
 * Fetch a page and merge its partials into this one.
 *
 * Exported so an island can navigate deliberately — after saving a record, for
 * instance — rather than only in response to a click.
 */
export async function navigate(url, options = {}) {
  const { method = "get", body = null, push = url, source = null, restore = false } = options;

  const regions = [...document.querySelectorAll(`[${PARTIAL_ATTRIBUTE}]`)];
  if (!regions.length) {
    // Nothing is marked as replaceable, so there is nothing to do here that
    // the browser would not do better.
    location.href = url;
    return;
  }

  // Where the reader is now, so going back can return them to it: kept on the page's own history
  // entry (it survives a reload) and in memory. Only when leaving forward: on Back or Forward the
  // browser has already moved to the other entry, and this would overwrite its place with ours.
  if (push !== null) {
    const box = scroller();
    const here = box ? { x: box.scrollLeft, y: box.scrollTop } : { x: scrollX, y: scrollY };
    scrollPositions.set(location.href, here);
    history.replaceState({ ...(history.state ?? {}), sluurpScroll: here }, "");
  }

  inFlight?.abort();
  const controller = new AbortController();
  inFlight = controller;

  const busy = [source, ...regions].filter(Boolean);
  for (const element of busy) element.setAttribute(LOADING_ATTRIBUTE, "");

  try {
    const early = method === "get" && body == null ? preloaded(url) : null;
    const response = (early && (await early.catch(() => null))) ?? await fetch(url, {
      method,
      body,
      signal: controller.signal,
      headers: { "X-Sluurp-Partial": "1" },
      credentials: "same-origin",
      redirect: "follow",
    }).then(read);
    if (controller.signal.aborted) return;

    if (!response.type.includes("text/html")) {
      // A redirect to a file, or an error page the server means to be shown
      // whole. Hand it back to the browser.
      location.href = response.url || url;
      return;
    }

    const document_ = new DOMParser().parseFromString(response.text, "text/html");
    await stylesheetsOf(document_);
    const apply = () => {
      swap(document_, regions);
      if (push) history.pushState({}, "", response.at ?? push);
      shown = location.pathname + location.search;
      restoreScroll(restore);
      announce(document_);
    };

    const wantsTransition =
      document.querySelector(`[${TRANSITION_ATTRIBUTE}]`) &&
      typeof document.startViewTransition === "function";

    if (wantsTransition) {
      // The callback runs between the browser's two snapshots, which is what
      // lets it animate from one to the other.
      await document.startViewTransition(apply).finished.catch(() => {});
    } else {
      apply();
    }
  } catch (error) {
    if (error.name === "AbortError") return;
    // A network failure is not a reason to leave the reader on a page that
    // now says it is loading.
    console.error("[sluurp] navigation failed, falling back:", error);
    location.href = url;
  } finally {
    if (inFlight === controller) inFlight = null;
    for (const element of busy) element.removeAttribute(LOADING_ATTRIBUTE);
  }
}

/**
 * The new page's own stylesheets (a page's `business.css`) put in the head and loaded before it is shown: swapped in
 * without them, it showed unstyled first.
 */
function stylesheetsOf(incoming) {
  const have = new Set([...document.querySelectorAll('link[rel="stylesheet"]')].map((l) => l.href));
  const loading = [];
  for (const link of incoming.querySelectorAll('head link[rel="stylesheet"]')) {
    const href = new URL(link.getAttribute("href"), location.href).href;
    if (have.has(href)) continue;
    const added = document.createElement("link");
    added.rel = "stylesheet";
    added.href = href;
    loading.push(new Promise((done) => ((added.onload = done), (added.onerror = done))));
    document.head.append(added);
  }
  return Promise.all(loading);
}

/**
 * Merge each incoming region into the one already on screen.
 *
 * Regions are matched by name. One the new page does not have is left alone
 * rather than emptied: a partial that is absent usually means a layout that
 * does not include it, not one that wants it blank.
 */
function swap(incoming, regions) {
  for (const region of regions) {
    const name = region.getAttribute(PARTIAL_ATTRIBUTE);
    const replacement = incoming.querySelector(
      `[${PARTIAL_ATTRIBUTE}="${CSS.escape(name)}"]`,
    );
    if (!replacement) continue;

    // Morph rather than assign innerHTML: the walk keeps focus, selection,
    // scroll position and anything typed but not submitted, which is most of
    // what a partial navigation exists to preserve.
    morph(region, replacement.innerHTML);

    // Attributes on the region itself can change too — a class that marks the
    // current section, say.
    for (const attribute of replacement.attributes) {
      if (region.getAttribute(attribute.name) !== attribute.value) {
        region.setAttribute(attribute.name, attribute.value);
      }
    }
  }
}

/** Put the reader where they expect to be. */
function restoreScroll(restore) {
  const remembered = restore ? (history.state?.sluurpScroll ?? scrollPositions.get(location.href)) : null;
  if (remembered) {
    (scroller() ?? window).scrollTo(remembered.x, remembered.y);
    return;
  }
  if (location.hash) {
    document.getElementById(location.hash.slice(1))?.scrollIntoView();
    return;
  }
  (scroller() ?? window).scrollTo(0, 0);
}

/**
 * Tell a screen reader the page changed.
 *
 * A partial swap does not move focus or reset the document the way a real
 * navigation does, so without this the page silently becomes a different page
 * for anyone not watching it.
 */
function announce(incoming) {
  const title = incoming.querySelector("title")?.textContent;
  if (title) document.title = title;

  let region = document.getElementById("sluurp-nav-announcer");
  if (!region) {
    region = document.createElement("div");
    region.id = "sluurp-nav-announcer";
    region.setAttribute("role", "status");
    region.setAttribute("aria-live", "polite");
    region.style.cssText =
      "position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap";
    document.body.append(region);
  }
  region.textContent = title ? `${title} loaded` : "Page loaded";
}

export default navigate;
