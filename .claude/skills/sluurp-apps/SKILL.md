---
name: sluurp-apps
description: Build or change an app that runs on Sluurp (the one-file Rust backend in this repo) — its schema, pages, server functions, hooks, jobs, i18n and UI — the way MikroSchool is built, with the Sluurp UI kit, MikroSchool's look and Apple's Human Interface Guidelines. Use whenever work touches examples/*/app, schema.json, client/kit, or a new Sluurp app.
---

# Building apps on Sluurp

Sluurp is a backend in one binary: SQLite per project, collections with rules
that compile to SQL, auth, files, realtime, functions in QuickJS, and a
frontend served with **no build step** — `.tsx` is compiled on request, npm
packages are vendored, not bundled. MikroSchool (`../sluurp-mikro-school`) is
the reference app: when unsure how to do something, find how MikroSchool does
it and do the same.

Read before designing UI: [design.md](design.md). Before using a component:
[kit.md](kit.md).

## An app's shape

```
sluurp-examples/<app>/
  schema.json          collections, fields, rules, settings, seed records
  app/
    index.html         loads /_/theme.css, /_/typeset.css, /_/tw.css, then the app's theme.css
    app.tsx            the shell: sidebar, header, routes (hash routes, #/<page>/<detail>)
    theme.css          retunes Sluurp's tokens; almost no custom classes
    i18n.json          {"key": {"en","fr","ro","de"}}, placeholders {{name}}
    session.ts         the Sluurp client, collections, `me`, notify/complain
    components.tsx     the app's icons (inline SVG) and small shared pieces
    pages/*.tsx        one file per page; returns a view, or { view, toolbar, title }
    functions/*.ts     HTTP endpoints: export rule, method, default(ctx)
    hooks/*.ts         before/after record writes, for rules SQL cannot say
    jobs/*.ts          cron: export schedule, default(ctx)
    views/*.ts         server-rendered live views
    islands/*.tsx      small interactive parts in static pages
    admin/*.tsx        admin extensions: export default = a screen, Block = a card on a
                       record, Action = More actions dialog, Bulk = selection bar;
                       title, icon, collections. Browser code: no secrets; ctx =
                       { api, toast, open, refresh } (+ record/ids, close)
    sluurp-deps.json, vendor/ what `sluurp add` fetched (import map + record)
```

Third-party code Sluurp itself ships (for its client modules and the
dashboard) is vendored the same way, into `vendored/` at the repo root:
`sluurp add npm:<pkg> --app vendored`. It is embedded, served at
`/sluurp-vendor/…`, and its import map (imports and scopes) joins every
app's. An app may vendor the same name at another version: its code gets
its own, and Sluurp's modules keep Sluurp's through scopes of their own.
Core client modules on top of it:

- `sluurp/pdf` — `pdfmake()` (pdfmake 0.3, lazy, ~600 KB brotli with Roboto),
  `addFont()`, `fileName(title)`. Make PDFs with it; never vendor pdfmake in an
  app. pdfmake draws QR codes natively: `{ qr: text, fit: 84 }`. Since 0.3
  `download()`, `getBlob()`, `getBase64()` return promises (no callbacks); docs at
  pdfmake.github.io/docs/0.3/. Always `await` them, so a failed PDF
  reaches the caller's `complain`. Fonts go on pdfmake (`addFonts`), never as
  a `createPdf` argument: 0.3 ignores it and fails on the missing font.
- `sluurp/qr` — `QrCode({ text, className })` inline SVG in `currentColor`;
  `qrUrl(text)` → `GET /api/qr?text=…`. Rust: `crate::qr::svg(text)`.
- Billing's invoice response carries `epc`: the EPC (SEPA) payment QR text
  while something is owed in euros to an IBAN — show it on screen and paper.
- **Payments are core** (`src/payments.rs`): payees (Stripe/Mollie + keys,
  superuser-set in the dashboard's Payments screen; billing issuers are
  payees too), `sluurp.payments.pay({ payee, amount_cents, description, ref,
  back })` → `{ url }`, back with `?paid=<id>` → `sluurp.payments.get(id)`
  settles it; `list({ ref: "ticket:*" })`. Webhooks at
  `/api/payments/webhook/{stripe|mollie}/{payee}`. Billing pays invoices and
  wallets through `payments::start/confirm`. Test in the Stripe sandbox with
  Bancontact (no card number).
- Billing reminders: settings `reminders` {after_days (0 = off), every_days,
  max, hour, language, link: "/#/billing/{id}"}; the scheduler lists a
  `billing-reminders:<project>` job; `remind` emails payers and returns `sent`.
  Background work in core gets a context from `Ctx::background(state, project)`.
- AI is the `ai` plugin (sluurp-plugins/ai): setting `ai` {provider anthropic|openai, model,
  base_url, api_key, effort, daily_per_person, embed_model}, off by default, set on its admin AI screen.
  Core calls no provider: `src/model.rs` asks the installed plugin with `model.ts` (READY, JSON,
  STEP, EMBED); with none, `ctx.ai` is null and `near` compares words. Plugins get `ctx.models.files()`,
  `.embed(gguf, texts)`, `.fit(text, schema)` and `ctx.serverFunctions.describe/call`. It only ever proposes:
  `POST /api/pages/{id}/propose` {prompt, mode add|revise|outline} returns
  blocks/rows (add), the whole page's blocks with `replace: true` and its
  tables kept in place (revise), or `subpages` [{name, description, blocks}]
  (outline); the model sees the page above, beside and under. The app shows
  it and a person applies. `page.may.ai` says whether to offer it.
- Pages hold no pages: a wiki's pages link to one another instead. Nothing
  in the UI files one under another — no "pages under this one", no "move
  to", no chain in a breadcrumb — and the agent has no move tool. (`parent`
  still exists on the server for older data; leave it alone.) Structure is
  links (`[[Name]]`), backlinks, and the folders a person makes in the
  sidebar. `sluurp.pages.search(q)` (2+ chars) = readable pages, name hits
  first, with snippets. A page's rules decide who reads it.
- Pages UI is core: `sluurp/pages` (client/sluurp-pages.ts + client/pages/*).
  An app calls `configurePages({ client, me, t, href, detail, notify,
  complain, ...optional: language, formatDateTime, displayName, initials,
  avatarFor, people, storageKey, readers/editors/choosable presets, groups,
  groupWord, arrangement, covers })` once, then renders `PagesScreen()` at its route and
  `SharedPage(token)` for share links; `pages`/`loadPages` feed a sidebar.
  Presets are `{ value, label: () => string, rule(group?) => rule|null,
  grouped?, groupOf?(rule) }`: MikroSchool's school/staff/class live in its
  app.tsx, not in the module. Words: merge `sluurp/pages/i18n.json` under
  the app's table (`{ ...pagesTranslations, ...own, locales }`). Also exported:
  BlockEditor, feedIcon/FEED_ICONS, headerTint/hueOf. `arrangement()` gives
  the app's own order for the wiki's home — `{folders, folderOf(page),
  order, move?}` — so the home shows the sidebar's folders and drags move
  pins there (MikroSchool feeds it from `sluurp.pins`; `placePin` in
  sidebar-pins is the shared placement). `covers()` adds the app's own
  gallery groups (`{title, items:[{name, title?, by?}]}`), each a file the
  app serves at `/assets/covers/<name>.jpg` with a `-thumb`. `members(person)`
  says who may be added to a page's people (default: anyone). The smallest
  whole app using it is sluurp-examples/wiki/app (one file, defaults only; the dev
  launch mounts it at /wiki/). School words (audience-school, chosen-pupils…)
  live in MikroSchool's i18n.json, not in the module's own i18n.json. `PagesScreen()`
  returns `{ view, toolbar }`: toolbar ("New page" on the wiki's home) goes
  in the app's header; a page's primary action belongs there, not in the
  body. BlockEditor takes `assist` + `onAssisted(undo)` for the selection
  bar (`POST /api/pages/{id}/assist`); a kept AI edit is one undo step, a
  toast with Undo, and a history checkpoint on the next save.
- Agent (tool use): `crate::ai::agent(ctx, system, prompt, tools, &mut
  impl Runner, steps)` — Anthropic tool_use (adaptive thinking) and OpenAI
  function calls. Implement `ai::Runner` (an async `run(Call) -> String`;
  an async closure is not Send for axum). `POST /api/pages/{id}/agent`:
  read tools (search_pages, read_page, read_rows) run within the caller's
  rules; propose tools (propose_page_text replace|append, propose_new_page
  with a `ref` later proposals can target, propose_rows) only record
  proposals. The UI (client/pages/agent.tsx) applies kept ones in order —
  pages, words, rows — with one Undo for all; a failure half-way undoes.
  More tools: read_history, propose_colours, propose_remove_blocks (a run of
  block ids, refused for the whole page; the card shows them struck), propose_table
  (columns text/number/bool/date/select + first rows; applied with
  pages.addTable + a table block; undone with pages.removeTable =
  DELETE /api/pages/{id}/tables/{table}, never the first table),
  propose_row_changes (update with `before` values, delete with the row as
  it was; undo re-creates a removed row with its own id).
  Test with a scripted OpenAI-shape model (tests/it/ai_agent.rs).
  Streaming: request with `Accept: application/x-ndjson` → lines
  `{"type":"step"}`…`{"type":"done"|"error"}` (the agent runs in a spawned
  task, steps sent through an mpsc channel); `sluurp.pages.agent(id, prompt,
  { onStep })` reads it. The UI is a floating field at the window's foot
  (over the page column, measured) and a docked, resizable right panel
  (html padding-right = its width; its edge is the kit's ResizeHandle, the
  sidebar's pill) — a bottom sheet under 1024px. Apps set
  `--sluurp-bottom-inset` for their own bottom bars (MikroSchool: tab bar).
- Kit tooltip for cut text ignores boxes that scroll: a scroll container
  is not "cut".
- Core modules may import JSON (`with { type: "json" }`): client/*.json is
  served as application/json. Words that ship with code sit under the
  server's published table in sluurp/i18n (the `shipped` layer), so a key
  not in the app's i18n.json still reads.
- Page links: words hold `[[Page name]]` (a page, by name, any case) and
  `[[@Name]]` (a person). BlockEditor `links` ({page(name) → href, options(q)})
  draws them as links in every line but the one being typed in, and `@`
  opens a picker. Renaming a page rewrites `[[Old]]` → `[[New]]` across the
  wiki; `sluurp.pages.backlinks(id)` lists readable pages linking in.
- Page notes: `_page_notes` (migration 32), `sluurp.pages.notes/addNote/
  updateNote/deleteNote` — comments shared with readers, and a person's own
  (`private`, `kind: ai` for a kept answer); replies inherit privacy; editors
  may delete shared ones. `sluurp.pages.ask` = a model's answer for any
  reader, writes nothing. BlockEditor `notes` (BlockNotes: count/open/ask/
  add/toAgent) draws bubbles and the words-chosen menu — a kit-style menu
  (rows with icons, separators), for readers too, across paragraphs when
  read-only. `pageNotes(page)` in page-view gives notes + the sheet.
- Agent memory: every run is kept in `_agent_runs` (migration 33) —
  prompt as asked, steps, summary, proposals, error, applied n, undone —
  `sluurp.pages.agentRuns(id)` (editors), `markAgentRun(id, run, {applied}|
  {undone})`; the agent's answer carries `run`. The panel loads earlier runs
  when opened (once a visit); Undo only for runs applied this visit.
- Notes for me: `GET /api/pages/notes/recent?since=` (answers to my notes,
  shared notes on pages I made or wrote in; readable pages only). The
  module exports `recentNotes`, `unreadNotes` (seen-mark in localStorage)
  and `loadRecentNotes()` (polls every minute and on focus) — MikroSchool
  badges Pages in the sidebar and tab bar; the wiki home lists New notes.
- Live nudges for Sluurp's own tables: `ctx.hub.ping(project, topic, about,
  |auth| who)` sends a bare event (ids only) to socket watchers of `topic`
  who pass the check; clients re-read through the API. Notes use topic
  `_page_notes` (private: author only); the pages module listens with
  `sluurp.socket({ subscribe: ["_page_notes"] })`.
- Block selection: dragging across lines picks them whole (Backspace
  deletes as one undo step, Ctrl/⌘+C copies, the words menu offers Ask /
  Comment / agent for them).
- Sidebar groups that fold: kit `SidebarMenuGroup({ icon, label, href,
  isActive, onClick, open, onOpenChange, badge, actions, children })` —
  the row navigates, only the icon-turned-twistie (on hover, own darker
  ground) folds; stays an icon on the rail. MikroSchool's Feeds, Pages and
  Messages use it.
- Publishing: `sluurp.pages.publish(id, changelog)` snapshots the words
  (setting `page_publishes:<id>`, newest first, 50); once published,
  readers (non-editors) get the last published name/icon/description/
  blocks — in read, list and search — editors the draft plus `draft:
  bool`; `published: {at, by, changelog}`. `publishes/publishedVersion/
  restorePublished` (restore = into the draft). Unread: `_page_seen`
  (migration 34) stores WHICH publish each user saw (`published_id`, not a
  time — a still test clock ties times); `unread` on list/read;
  `sluurp.pages.seen(id)` on opening. Tables' rows are not drafted.
- Page palette (client/pages/palette.ts): `look.palette` (hex list) or,
  unset, colours read from the cover (picture/gradient/colour) or earthy
  tones + the site's --primary; `pagePalette` signal is what everything
  coloured reads. Colours are stored as places (`c2`) so a new palette
  recolours all; named TINTS still honoured. Block `color` backgrounds pick
  from it. Set in the page's … menu: a strip whose cells each throw again
  (`rerollColour`), the two-dice button (`randomPalette`; the same Lucide
  `dices` icon everywhere) and paste (Coolors, Color Hunt, Lospec, or any
  colours), a Default/Cover pill, and a Saturation slider. A palette pasted
  into a table cell sets it too. `basePagePalette` is the palette as
  chosen, `pageSaturation` its saturation, `pagePalette` the two applied.
- `completePalette` (filling a cover's two or three colours up to seven) is
  seeded by its input: never `Math.random` for anything drawn again on a
  re-render, or reading mode and every redraw shift the colours.
- `look.accent` is which colour of the palette leads — the header's tint and
  the theme's primary. Set once (`accentIndex`), so throwing another cell
  again does not move it. `look.saturation` (`saturate`, 0 greys,
  `SATURATION_CHOSEN` 60 — or unset — as chosen, `SATURATION_MAX` 100 two
  thirds more vivid, gamut-mapped) changes only how the colours are shown;
  the stored ones never move, and the dice work on those. The old
  `vibrancy` is ignored. The server's `checked_look` (src/pages.rs) is a
  whitelist: a new look field must be added there or it is dropped on save
  and "resets on refresh".
- A coloured page is themed as an app is: `paletteTheme(palette,
  "light"|"dark", at)` in `sluurp/palettes` makes background, card, popover,
  muted, secondary, accent, border, input, primary, ring and chart-1…5 (the
  neutrals faintly tinted, the primary's label at 4.5:1), and page-view
  writes them as whole colours in a rule of its own. It is on the page's
  words alone: its menus, dialogs and the agent's input keep the app's
  colours, while what opens from the words — a day's calendar, a cell's
  menu — takes the page's (a `data-scope` on the words, not on the root).
  `paletteCss` is there for a theme to paste elsewhere.
- Theme tokens hold whole colours, as most themes do: `--primary:
  oklch(0.205 0 0)`, `#1f6feb` or `hsl(0 0% 9%)`, never a bare `0 0% 9%`
  triplet. Use them as `var(--primary)`; translucent is
  `color-mix(in oklab, var(--primary) 60%, transparent)` or `bg-primary/60`.
  A theme written for the same tokens pastes in unchanged.
- Simple tables: block type `grid` (client/pages/grid.tsx), stored as a
  Markdown pipe table in `text`; header cell `{group}` colours a column,
  `{group}` after a row's last bar a row; unhinted rows are striped.
  The block's `colours: {palette, custom?, saturation?, seed, borders?,
  zebra?}` is the look, kept apart from the words (LookControls in the
  block's menu: Saturation, Lines, Zebra rows, Palette). Unset saturation
  and no `custom` follow the page's; `custom` is the table's own palette
  (dice, copy as a Coolors link, paste, "Use the page's"); a new table
  takes the previous table's own palette. The old `vivid` (another scale)
  is dropped on load, and `{plain}` on the rule line still turns stripes
  off when `zebra` is unset. Fills have fixed strengths; lines are one
  width on or off (`lineColour` from the page ink leaning to the table's
  colour), so toggling Lines never moves the layout. `hexes()` reads
  Coolors URLs/exports. Pasted pipe tables become grids. Data tables stay `table`.
  In a cell: Tab and Enter walk on, the arrows walk the table (left and
  right once the writing point is at a cell's end; it lands collapsed at
  the near end, nothing chosen), Alt+arrow grows the table that way and
  goes into the new cell, Alt+Backspace takes the row away and
  Alt+Shift+Backspace the column. The block keeps its own undo (Ctrl+Z /
  Ctrl+Shift+Z, a run of writing one step), because a row added is beyond
  what the browser's undo knows; the + buttons are heard by it too. Its
  cells are spell-checked only while written in, and only if the page says
  so. The two + buttons are cut to the table's own size.
- Agent: `propose_page_text` mode `part` (from/to block ids, `replaced`
  shown struck) — prefer it over `replace`. No HTML from a model. Applying
  keeps an UndoPlan on the run (`_agent_runs.undo`, migration 36), so Undo
  works after a reload. `ai.rs` retries 429/503/529 and reads Gemini's
  `[{error}]`; clean_blocks unescapes `\"`.
- A reader of a page gets the type, Small text and Full width as their own
  (kept in this browser under `pages.look.<id>`, laid over the page's), plus
  Export as PDF, Contents and History as a changelog — the words, the
  comparison and bringing one back stay with its writers. `setLook` decides
  by `may.edit`, so nothing a reader touches reaches the server.
- A new page is empty: name, icon, what it is for, who sees and changes it
  — no columns, since columns belong to a data table block. The server
  starts it with one empty paragraph, so it does not fall back to showing
  the table every page is given. A page's name and description are written
  where they stand (Enter keeps, Escape puts back).
- The first cover swatch, and every new cover, is the palette's own
  (`{kind: "gradient", value: "palette"}`, `gradientCss`): an SVG mesh of
  the three or four liveliest colours — blurred pools, glowing ribbons
  (`mix-blend-mode: screen`), highlight, vignette and overlay grain (the
  CSS-Tricks grainy-gradient trick). Its layout is seeded (FNV + mulberry32)
  by `basePagePalette`, so saturation only fades it and a new palette lays
  it out anew; blur filters use `userSpaceOnUse` regions or they cut a seam.
  The title's greys on a light cover are computed from its lightness at a
  set contrast (`--cover-ink-soft` 7:1, `--cover-ink-faint` 4.5:1).
- A cover is a gallery picture or an upload, never a link: a picture fetched
  from a stranger's server would tell them who read the page. An app adds
  its own groups with `covers()` and vendors the files beside sluurp's in
  `<app>/assets/covers` (1,600px, `-thumb` at 360, credited in CREDITS.md).
- Dates: a column takes a day on its own ("2026-09-18", kept as that day's
  midnight UTC) as well as the whole of RFC 3339 — a model writes days. A
  day is chosen with the kit's DatePicker, never `input[type=date]`.
- When an accepted proposal will not go in, the agent hears why once per
  run (`tellable` strips addresses, paths, long keys and anything a
  database or a stack says) and tries again.
- Page email: `sluurp.pages.mail()/setMail("off"|"now"|"daily")`
  (`_page_mail`, migration 35, keeps the setter's collection and lang).
  A publish is told to pinners + `_page_seen` readers, a shared person
  note to the page's makers and to whom it answers — never the actor,
  only those `may_read` as themselves. "daily" queues in
  `_page_mail_queue`; the `page-digests:<project>` cron (07:00, listed
  only when someone chose daily) sends and empties it. Links carry the
  mount; `#/pages/<id>:changes` opens the changes dialog. Mail goes out
  in `tokio::spawn` — tests poll `Recorded`. Server words in
  `src/messages.json` (`pages.mail-*`).
- Page history: before a change to name/icon/description/blocks the old
  words are kept (setting `page_versions:<id>`, 50 max); one person's saves
  within 10 min are one version; `checkpoint: true` on update forces one
  (use it before a model replaces the words). `sluurp.pages.versions/
  version/restore`; restore keeps the current words as a version first.
  Rows are not versioned. Editors only.
  Pitfall: a grid wrapping truncated rows needs `grid-cols-1`, or the track
  grows to the text and the page scrolls sideways on a phone.

- A person's own look: MikroSchool's look.ts turns a palette into the same
  tokens a page's does (plus `--ms-header`) and writes them as one
  rule over the stylesheet. A person's choice is kept on their account
  (`users.palette`, a JSON list of hex) with a copy in this browser so the
  app is painted before the account loads; behind it the school's own
  (`orgs.palette`), which its administrators set on the School page, and
  behind that sluurp's. `palettePicker` in components.tsx is the kit menu
  they are chosen from, with a die beside it.
- Field-level `writable` rules keep part of a row with somebody else: the
  school's colours are its administrators' while its name, address and
  allowance stay superuser-only, with one `update` rule for the row.
- A rule that needs no row settles whole: every comparison folds, and so do
  `AND`/`OR` of the results (src/storage/filter.rs), which is what makes a
  rule written for a signed-in caller a plain deny for an anonymous one in
  `/api/acl` rather than "conditional". A rule mentioning a *column* is a
  question about rows, and stays conditional — if a surface shows a
  collection it should not, look for a row term in its rule.
- End to end encryption is core: `sluurp/e2e` (client/sluurp-e2e.ts) and
  `src/e2e.rs` (`_e2e_keys`, `_e2e_sealed`, `_e2e_links`, `_e2e_devices`;
  migrations 38-40). ECDH/ECDSA P-256 per person, scope keys (AES-GCM)
  sealed to each member with ECIES+HKDF, signed messages, a PBKDF2 600k
  backup the server cannot open. `e2e.configure(client, user)` first;
  `status()` = none | locked | ready; `encryptText/decryptText(scope, …)`,
  `encryptFileAlone` + `keep` + `linkKey` for files, `search` over a local
  index (the server holds ciphertext, so search is per-device).
  MikroSchool's secure.tsx is the shape to copy: `ensureKeys()` (a dialog),
  `sealedBody`/`readable`, a scope of `conversation:<id>`.
  - Messages are always encrypted; a draft is sealed to its writer alone
    (`own:<user>`); a chat file goes up encrypted with a key of its own,
    the key riding inside the sealed message and the bytes fetched through
    an `/api/e2e/links/<token>/bytes` token (so the room opens it and the
    server holds ciphertext). File names, types and sizes stay in the clear.
  - Keys already set are never replaced silently: `PUT /api/e2e/me` refuses
    a different public key unless `replace: true`, which the UI asks for
    outright ("start again", old messages stop opening). Replacing them
    orphans every scope key sealed to the old ones.
  - A new browser is let in by one already in: `askToJoin()` (its own key
    pair, four words from `sayable`), `waiting()`/`letIn(id)` on the device
    that holds the keys, `joined()` on the asker — which it resumes on the
    next visit rather than asking twice. `setup`/`unlock` keep the private
    JWKs beside the unexportable copies, which is what lets a device pass
    them on; keys made before that cannot, and say so.
  - Three reasons a message will not open, and each says so: locked here,
    not yet given the key (`code: "share-again"`), or sealed to keys since
    replaced (`code: "sealed-to-old-keys"`, or the message being older than
    `keyMade(scope)`). When nobody else holds a scope's key, a new one is
    made so the conversation keeps working.

**Hot reload swaps, it does not reload**, when code is shaped for it:
components are PascalCase top-level functions returning an element; screens
are top-level `…View`/`…Page` factories returning `{ view, toolbar }` (named
or `export default`), whose `const x = signal(…)` locals are kept by name.
Read a nested screen's view as a function — `{() => chat.view()}` — so a
new version is drawn where the old one was. Beyond components:

- **Plain modules** (words, helpers, options) swap through the component
  modules that import them, directly or through other plain modules; each on
  the chain is loaded as a new copy pointing at the next (Vite's `?t=` up to
  an accepting boundary). A chain ending in a plain module nothing imports
  reloads (Vite's dead end).
- **Import cycles** swap: every copy on the chain carries the same query, so
  the cycle closes among the new copies. A copy that throws as it loads (a
  value read before it is set) reloads, as Vite and oj do.
- **JSON, `?raw`, `?url` and `.module.css` files** swap through their importers.
- **Adding a file, or deleting one nothing imports now,** changes nothing;
  one a `import.meta.glob` matches swaps the module holding the glob.
- **An edit that will not load** (syntax error, missing file) shows the
  overlay over the page as it was, with no reload. It is tried again after
  the next change, so a save that lands importer-first recovers (also when
  the missing file is made empty first and written a moment later); the fix
  takes the overlay away. Changes are handled one at a time, in order. The
  server's `hot …` log says what happened: swapped in place, did not load
  (shown in the overlay), not used by the page, saved unchanged, or reloaded.
- **Reloads**: `.env` edits, `index.html`, a worker's files (the running
  worker keeps its code), and an edit to a **top-level statement** (the
  entry's `mount(…)`, a listener): those run once, so a module whose
  statements changed reloads instead of claiming a swap. Keep the reader's place in the address.

**Module features without a build** (Vite's, done as the file is served;
typed in `types/sluurp-extra.d.ts`):

- **`import.meta.glob`** in `.ts`/`.tsx`: `import.meta.glob("./widgets/*.tsx")`
  is `{ "./widgets/a.tsx": () => import(…) }`; `{ eager: true }` gives the
  modules, `import: "name"` one export of each, `query: "?raw"` each file's
  text. Patterns take `*`, `**`, `?`, `{a,b}`, `!exclude`, relative or from
  the root. Use it instead of hand-kept registries.
- **`?raw` / `?url`**: `import sql from "./report.sql?raw"` is the file's
  text (prompts, templates, SVG markup); `import href from "./logo.svg?url"`
  its address, with `?v=` from the file's time so an edit is fetched anew.
- **CSS modules**: `import styles from "./card.module.css"` renames each class
  to the file's own (`styles.title` → `title_3fa9c1`; `:global(.x)` stays) and
  puts the rules on the page. Prefer Tailwind; use a module for what Tailwind
  can't say (third-party markup, `::after` content).
- **`import.meta.env`**: `MODE`, `DEV`, `PROD`, and only the `PUBLIC_*`
  values of the app's `.env`, `.env.development`/`.env.production` and the
  server's environment, so secrets can share the file.
- **Workers in TypeScript**:
  `new Worker(new URL("./crunch.ts", import.meta.url), { type: "module" })`.
  The worker may import `sluurp/*` by name: workers have no import map, so
  the server resolves bare imports for them, marking `?worker` down the chain.
  In production each worker is a bundle of its own (see Production bundle);
  write the `new URL("./x.ts", import.meta.url)` literally, with a string, or
  it is not found.
- **Preloads (the manifest)**: each HTML page is sent with a
  `<link rel="modulepreload">` for every module it will import, the app's and
  the library's (MikroSchool: 118), so even a first visit fetches them at
  once; `GET /_sluurp/manifest?page=/` lists them. Only static imports count:
  keep rarely used heavy screens behind `import()`.
- **Warm-up**: serving a module compiles what it imports, and theirs, on one
  background thread, so each is ready when asked for.
- **Dev proxy**: `proxy.json` beside `index.html`, as Vite's `server.proxy`:
  `{ "/legacy": "http://localhost:3000", "/reports": { "target": "…", "rewrite": "/api/reports", "ws": true } }`.
  Longest prefix wins; method, headers and body pass with the target's `Host`
  and `X-Forwarded-*`; answers stream back (SSE too); redirects go to the
  browser; `"ws": true` proxies WebSockets. Read again when edited; only the
  app at `/`. The page calls `/legacy/…` on its own origin, with no CORS.
- **CSP nonce**: write `'nonce-{{csp-nonce}}'` in the page's
  `<meta http-equiv="Content-Security-Policy">`; each response gets a fresh
  nonce on every `<script>`/`<style>`/`<link>` (Sluurp's injected ones too),
  and code-made ones get it through `createElement`. Put the nonce under
  `style-src-elem` and allow `style-src-attr 'unsafe-inline'`; markup written
  with `innerHTML` gets no nonce, so style it with `adoptedStyleSheets`.

**Improving hot reload happens in the hot lab** (`e2e/hot-lab/app`,
`preview_start hot-lab`, port 8094): one card per kind of edit, each with
state and a `"v:N"` marker, a scoreboard (swapped / shows / kept), and a
strict CSP over all of it. A new case is a scenario file, a row in
`SCENARIOS`, and its path in `e2e/tests/hot-lab.spec.js`, which edits every
file on a copy and asserts no reload, no lost state and no CSP violation.
The test opens it as `/?dialog`, which also opens the dialog scenario and
checks it stays open; without it the lab opens with nothing covering it.

Run it: `node scripts/dev-server.mjs 8091 --public ../sluurp-examples/<app>/app`
(or `preview_start` with the name in `.claude/launch.json`). Hot reload swaps
components in place and keeps their signals; Rust changes need a restart.

**When `cargo build` says `sluurp.exe` is "Access is denied"**, something
runs `target/debug/sluurp.exe`: a running preview server or another
session's e2e run (list with `Get-Process | ? Path -like *sluurp*`). Stop
your own preview; otherwise build aside with `CARGO_TARGET_DIR=target/lab`
and point the tests at it with an **absolute** `SLUURP_BIN` (a relative one
fails every test: servers start from the repo root). Time requests against
`127.0.0.1`, not `localhost`: on Windows `localhost` adds ~200 ms of lookup.

## The server side

- **Schema** is data, not migrations: `schema.json` → `sluurp import` for a
  fresh project, `sluurp schema plan|apply <file>` to bring a live one up to
  it (adds and changes, never drops without `--drop`). Field types: text,
  number, bool, email, url, date, json, select, relation, file.
- **Rules** are filter expressions: `@request.auth.id = author`,
  `@request.auth.staff = true`. They are enforced in SQL for list, view,
  create, update, delete, and per field (`writable`). Never filter by owner
  in the client as if that were security — the rule is the security.
- **Settings** (`schema.json` → `settings`) are project keys with string
  values: `pages.create`, `billing` (a JSON string).
- **Core modules** already exist; use them rather than rebuilding them:
  social feeds (`sluurp.social`), Notion-style pages (`sluurp.pages`), pins,
  conversations/mail, files with quotas, billing (`sluurp.billing`:
  issuers, catalogue, subscriptions, invoices, payments, wallets), i18n
  sessions for translators. New generic features belong in core
  (`src/<module>.rs` + a migration in `src/storage/migrations.rs` + routes in
  `src/api.rs` + `client/sluurp.js` + `types/sluurp-client.d.ts`), the app
  only gets its screen.
- **i18n is one library for every app**: `sluurp/i18n` (`createI18n({ table,
  storageKey, appName })`, `t`, `i18n.connect(client)` for live updates,
  sessions and translate mode, `i18n.languages()`, `i18n.formatDate*`,
  `i18n.menuItems({ heading, translate })` for the account menu). The app at
  `/`, each mounted app (`/reports/`) and the dashboard (`_admin`, rows in the
  `_system` project) each have their own `i18n.json` and table; a mounted
  app's rows are stored as `<app>::key`, never seen outside the server. The
  dashboard's strings are English-as-key: `tr("Save changes")`,
  `tr("Sent to {0}.", x)` from `ui/i18n.ts`; add new ones to `ui/i18n.json`.
- **Sluurp's own messages** are translated: `src/messages.json`, `{name}`
  placeholders, picked by `Accept-Language` (the client sends the app's
  locale). A new server error is a key there in all four languages.
- Money is integer minor units (cents). Dates are `YYYY-MM-DD` strings.
- **A new collection in a live project**: `sluurp import schema.json` refuses
  once its seed rows exist. Import a document holding only the new
  collection — `{"collections": [ … ]}` — and restart nothing. Import does
  **not** add a field to a collection that already exists: when a setting
  needs a home, give it a small collection of its own (MikroSchool's
  `app_settings`, one row per name) rather than a column on `orgs`.
- **What the rule language cannot ask**: who is in a conversation, who
  started one. So per-person state about rooms is a row keyed by the member
  (`member = @request.auth.id` on every rule — `mutes`, `assistant_turns`),
  room-wide state readable by anybody signed in with writes held to the
  writer (`reactions`, `pins`, `rooms`), and "who may" beyond that is the
  application's to offer, said plainly in the schema's `$comment`.
- **Functions cannot read project settings.** A key the browser must use
  (the GIF service's) is a row an administrator writes and everybody signed
  in may read — which is what a key used in a browser is.
- **Talking to the model**: `POST /api/ai/chat` `{ turns: [{role, text}],
  system? }` → `{ text }`, anybody signed in when a model is set up (Rust:
  `ai::chat`). Turns go as turns, a history that does not alternate is
  repaired, and a request is bounded. Say where the words are typed that
  they leave the school.

## The client side

- Reactivity: `signal`, `computed`, `effect`, `onMount`, `onCleanup`,
  `untrack` from `sluurp/reactive`; `x.update((was) => next)` sets from the
  old value. JSX renders real DOM once, and **the compiler makes what can
  change follow what it reads** (`src/reactive_jsx.rs`, as Solid): write
  `{t("x")}`, `class={open() ? "a" : "b"}`, `{post().likes}` — never
  `() =>` around them. Left as written: handlers, `ref`, literals, bare
  names (a signal by name is followed), functions, JSX, PascalCase calls,
  and calls to `sluurp/ui` / `sluurp/reactive` (`each`, `fresh`,
  `computed`). `// @sluurp static` keeps a file as written.
- **Components are JSX** (`<Button variant="ghost">Save</Button>`), never
  `Button({…})` calls, except a handle whose methods you use
  (`Sidebar({…}).rail()`). A component's dynamic props are memo getters;
  **destructured props stay current** (`function Card({ title, size = "md",
  ...rest })` reads `title` as `props.title`); a default applies only when
  not given (`null` is given); `{...props}` keeps getters. `children` is
  read once as the component starts: one that shows its children later
  (Loading, Reveal, Show) reads `props.children` then. Components are built
  untracked; never patch tracking per site with `untrack`.
- **`<Show when={x()} fallback={<p/>}>…</Show>`**, **`<Switch>` /
  `<Match when>`** and **`<For each={rows()} by="id">{(r) => …}</For>`**
  (from `sluurp/ui`) for parts that come and go and hold user state (an
  input, a composer) or cost something: built only while shown, rebuilt
  only when the answer flips (a For row kept while the list changes),
  ended when they go. A function child of Show/Match gets the value;
  `keyed` rebuilds per value. A changing attribute, text, or cheap icon
  swap needs none of them. `each(items, key, render)` is For's engine.
- `fresh(() => …)` from `sluurp/ui`: a child that builds things per run
  and ends them with the run; rarely needed now that Show/For exist.
- Data: `sluurp.collection<T>("name").list/listAll/getOne/create/update`,
  filters in the rule language, `quote()` for values.
- Pages return `{ view, toolbar, title }` when they put actions in the
  header or a crumb after the page name. The header holds the page's
  actions; the page body holds content, not toolbars.
- Routes are readable: `href("billing", id)` → `#/billing/<id>`. No encoded
  ids or `%3A` in URLs.
- i18n: every word the user reads is `t("key")` in `i18n.json`, in en, fr,
  ro and de. App placeholders are `{{n}}` (server ones are `{n}`).
- Errors: `complain(error)`; success worth saying: `notify(text)`.
- **Where somebody is inside a page belongs in the address**
  (`#/messages/chat/<room>`, `place(id, what, more)` in MikroSchool's
  app.tsx, rewriting in place): a reload, a hot reload and a link then land
  there. State kept only in a component is lost whenever it is rebuilt.
  A view built beside another (the chat beside the mail) must write the
  address only while it is the one on screen.
- **The shell is the viewport** (`ms-shell`, 100svh, overflow hidden) and
  `.ms-page` scrolls. A screen that scrolls inside itself (the chat) takes
  `flex min-h-0 flex-1` — never `h-[calc(100svh-…)]`, which is a guess, and
  a guess a few pixels out gives the window a second scrollbar.

### The chat (`pages/messages-chat.tsx`), and what it taught

- A room's live events ride the topic it already has:
  `socket.emit(topic, "reacted" | "pinned" | "dressed", data)`, and each
  browser re-reads what changed rather than trusting the payload.
- What a message carries is a line inside the sealed body: `\u0000file:{…}`
  (token + the file's own key), `\u0000sticker:pack/file`. `attachmentsIn`
  in `secure.tsx` splits them out; clean them before showing a message
  anywhere else — a file line holds a key.
- **Stickers**: packs in `assets/stickers/packs/<pack>/`, listed in
  `packs.json` (a file, or `{ file, sheet: {cols, rows, frames, width,
  height}, fps }`). `sticker.tsx` draws them: a sprite sheet is stepped by
  translating `100 / cols` per cent — the per cent is of the whole sheet,
  not one frame. Plays 3 cycles on arrival, still after, again on hover;
  still in the pin bar. An animated WebP/GIF in an `<img>` cannot be paused,
  so "still" paints it into a canvas and swaps the live `<img>` in on hover.
- **Bubbles are shrink-wrapped** (`shrinkwrap.ts`, `@chenglou/pretext`
  vendored): the narrowest width holding the same lines. Read the font
  from a probe after the transcript is mounted — `getComputedStyle` of a
  detached node answers nothing.
- **GIFs**: searched in the searcher's browser; the chosen one is fetched,
  encrypted and uploaded into the room as an ordinary attachment, so no
  reader's browser ever reaches the service. Same GIF, same room: reuse the
  stored copy by name with a fresh link; another room gets its own copy.
- **Aiming the chat from elsewhere**: set `showMessage` `{ room, message }`
  (exported) and navigate; the chat enters the room and flashes the message.
- **Deleting a message** keeps its row: `deleted` is set and the body is
  blanked (`DELETE`/`restore` on `/api/conversations/{id}/messages/{m}`),
  so a reply still has something to point at and the list's last line says
  "Message removed". The author may take it back for a while.
- **Read receipts** are the member's `read_through`, which the server
  already keeps; the room hears a `read` Emit and draws the others' faces
  under the last message each has read.
- **Drafts** are sealed to the writer alone with the `own:<user>` scope —
  the server lets only that user use it — one `chat_drafts` row per member
  and room; the list shows "Draft:" where the last line would be.
- **Link previews** are fetched by the server (`GET /api/link-preview`,
  `src/previews.rs`, same SSRF rules as a function's `fetch`), never by a
  reader's browser. The sender puts the card inside the sealed message as
  `\u0000link:{…}`, and the card's picture (640 px) is encrypted and
  uploaded as a file of the room's, so readers ask nobody anything.
- **Reactions** are one pill under the message (the marks and a count).
  Pressing it opens who put which; one's own is taken off only there, by a
  deliberate tap — never by pressing the pill. The quick bar ends in a `+`
  that shows the kit's `EmojiPanel` inside the same popover (a nested
  popover closes with its parent).
- **School life** (MikroSchool): Grades (`#/grades/<class>/<subject>`, marks
  1–10 by kind, averages; a family sees its own), Attendance (a month grid
  from `absences`, a click cycles all day → first half → second half →
  present), Planning (`plans`, a row a week and subject, ticked when
  taught), Forms (`forms` + `form_answers`: questions text/choice/yes-no,
  once per child, signed by typing a name, answers table, "Remind the rest"),
  Trips (consent form made with the trip; "Tell the families" writes each a
  sealed mail thread), Optionals (`optionals` + `enrolments`, places), and
  Newsletter (a Page's link or a plain message to the families of a class
  or the school). Shared helpers in `school.ts`: `pupilsOf`, `myChildren`,
  `subjectsOf`, `familiesOf`, `writeTo` (one thread per family, so replies
  stay private). Each page is staff's view or a family's view by `isStaff()`.
  Also: Agenda (`events` by class and week; homework may be handed in —
  `submissions` with a file, feedback and a mark), Meetings (`slots` a teacher
  offers, families book; hooks/slots.ts lets a family only book a free one or
  let its own go; an online one carries a Jitsi link), Class council
  (`councils`: term averages, a decision families read), Photos (`albums` +
  `album_photos` — `photos` is taken by the e2e seed), Bookings (`resources`
  × lesson slots), Pupil files (`file_fields`/`file_values`, the school's own
  fields, CSV export), Statistics, Helpdesk (`tickets`), report cards and
  absence letters as PDFs (report-pdf.ts), attendance CSV, trip charges into
  Finances, a morning job reminding families of forms nearly due (`nudges`).
- **Notices** (notices.tsx, MikroSchool): a `notices` collection (`user,
  title, body, href, read, mailed`), a bell in the header with the unread
  count, live arrival over the socket, and `tell(people, title, body, href)`
  wherever something happens. MikroSchool's `jobs/notice-mail.ts` (every
  five minutes) mails a person's unread ones as one letter once they have
  waited three minutes, with links (`href` kept as the app writes links,
  `#/meetings`), and marks them `mailed`. hooks/notices.ts: families may
  only notify staff.
- **`ctx.mail({ to, subject, text })`** in a function or a job sends through
  the project's mail settings and answers `true` if it went, `false` where
  mail is not set up (hooks and views may not send). `ctx.link("#/grades")`
  makes an app place a whole link (settings' base URL, else the app's host).
  A job's `ctx.body.scheduled` is the scheduler's clock — use it for "now",
  so tests with a fixed clock hold.
- **Search** (Ctrl-K, `discover.tsx`): feeds and pages filter in memory,
  files are a server query, and messages come from `searchMessages` — this
  browser's own index of what it has opened (plaintext ones are remembered
  too). Say so under the results.

### Pages as books and as a graph

- A page is a book when it holds a `contents` block: its chapters are the
  pages its `[[links]]` name, in link order, once each
  (`GET /api/pages/{id}/chapters`). The book being read travels with the
  reader (sessionStorage), so the same page can be a chapter of two books;
  a chapter reached from one shows "Chapter N of Book" and Previous/Next.
- `GET /api/pages/graph` answers readable pages and the links between them.
  The Graph tab lays it out with **d3-force**, drawn by hand into an SVG
  sized to its box in pixels (so names read the same on a phone), live and
  draggable, still for `prefers-reduced-motion`.

### Core client libraries to reuse, not rebuild

- `plugin:ai` (the ai plugin; `sluurp/ai` resolves to it too): `assistant({ client, system, load, save, forget, words })`
  gives a conversation with the school's model — `turns`, `loaded`,
  `asking`, `unanswered` (why there is no answer, worded by the server for
  a busy provider or the day's share used), `ask`, `retry`, `stop`,
  `clear`, plus `writing` (the answer so far — it streams), `retryFrom(turn)`
  and `edit(turn, text)` (which drop what came after). `sluurp.ai.chat` for
  one question, `sluurp.ai.stream(turns, { onText })` for one as it comes
  (`POST /api/ai/chat` with `Accept: application/x-ndjson`: `{type:"delta",text}` lines, then the answer or `busy`/`limit`). The
  app keeps turns in a collection of its own; the server holds the model,
  the key and each person's daily share (`/api/ai`, the plugin's AI screen).
- `sluurp/theme`: `createTheme({ storageKey, bands, onChoose })` paints a
  person's palette over a shared one (`theme.shared`) over the stylesheet,
  light and dark, with `--band` colours on the `bands` selectors;
  `PalettePicker` is the swatch menu. The app only says where palettes are
  stored.
- `sluurp/markdown`: `Markdown({ text })` draws chat-sized Markdown —
  paragraphs, headings, lists, quotes, code, bold, italic, http(s) links —
  element by element, never through innerHTML, so a model's text cannot
  inject markup. Pages are for documents.
- Anything generic an app builds goes here as `client/sluurp-<name>.ts`:
  route in `src/admin.rs`, import in `src/dev.rs`, path in `tsconfig.json`.

### Third-party code Sluurp itself uses

Core client code (`client/`) imports vendored libraries by name. They live
in `vendored/` (embedded in the binary, joined into every import map):
`cargo run -- add npm:d3-force --app vendored` (`--as pdf` to keep a
name). No hand-written declarations: copy the new entries of
`vendored/vendor/npm/tsconfig.paths.json` into the root `tsconfig.json`
`paths`, prefixed with the folder. Import them dynamically where only one
screen needs them. An app vendors its own with `sluurp add npm:<pkg>`.

**`sluurp add npm:<pkg>` / `jsr:@scope/name`** (`src/npm_source.rs`) vendors a package from npm's (or JSR's) own tarball,
not a CDN's build:
- Files byte for byte npm's under `vendor/npm/<name>@<version>/`, only what the
  entry reaches; a dependency once per version, shared; a package's bare
  imports resolved by an import-map scope of its own.
- Safer than `npm install`: versions at least `--min-age` days old (3), install
  scripts never run (reported), provenance recorded and a downgrade of it
  refused (`--allow-trust-downgrade`), OSV vulnerabilities reported, the
  tarball's integrity checked.
- A UMD script (pdfmake) gets an ES wrapper in `vendor/npm/.modules/`:
  `import pdfMake from "pdfmake"`; its globals found by running it in QuickJS.
  The first version loaded keeps the global; another keeps its own copy.
  Read the wrapper's default export, never `globalThis.X`.
- Types: the package's `.d.ts` or `@types/…`, listed in
  `vendor/npm/tsconfig.paths.json` for tsconfig.
- `import { format } from "date-fns"` is served as an import of
  `date-fns/format.js` when the package says `sideEffects: false` (38 files, not
  304), and the preload manifest lists exactly those.
- CommonJS (React 18, `ms`, `lodash.*`) becomes one ES module in
  `vendor/npm/.modules/`, bundled by rolldown with its dependencies at vendor
  time (`NODE_ENV` production); named exports found by running it in QuickJS.
  Its dependencies are recorded but never served. Fonts stay `font:`.
- A store shared by every app, like pnpm's (`SLUURP_STORE`, else
  `<data dir>/sluurp/store`): tarballs by sha512 integrity, re-checked on read;
  registry documents with their ETag, not asked again within the registry's
  `max-age` (300 s), then revalidated (`304`). npm's `_cacache` tarballs and
  pnpm v10's store files are used too, each checked by its hash (Yarn's are not:
  no per-file hashes, or repacked). `--offline` uses only these and skips OSV.
  Dependencies are resolved level by level, 16 documents and tarballs at once
  (`Resolver::warm`), before the import walk; files are written on all cores,
  unchanged ones skipped (`vendor::write_files`). d3@7 (669 files): cold 7 s
  (was 19), warm 2.5 s, offline 0.75 s. `sluurp cache` shows the package store
  and the data dir's production bundles; `sluurp cache clear` empties both
  (never npm's or pnpm's).
- `sluurp outdated` lists added npm/JSR packages: current, wanted (newest in the
  range), latest, each at least `--min-age` days old, with notes (would lose
  provenance, deprecated). `sluurp update [names] [--latest]` re-adds them the
  careful way (`--latest` raises the range, `^` kept, exact stays exact), then
  prunes what only the old version needed: a top-level record lists its
  `dependencies` (like a lockfile); records without that fall back to import-map
  scopes and `tsconfig.paths.json`; dead scopes, editor paths and empty folders go
  too. After updating one of Sluurp's own (`--app vendored`), rebuild the binary
  (it embeds them) and check what uses it in a browser, not only file names.
- `sluurp vendor check` compares files with `sluurp-deps.json` (offline); an app's old `importmap.json` and `vendor.json` are folded into it on first read;
  `sluurp vendor verify` holds them to their sources: each npm tarball fetched
  again against the registry's integrity hash and every vendored file compared
  byte for byte (catches a file and its hash changed together), unpublished,
  deprecated, lost provenance and OSV reported; CDN files re-fetched and
  rewritten as vendoring does (`as_vendored`) before comparing, drift a warning.
  Errors exit non-zero, for CI. Files Sluurp wrote (`.modules/` wrappers and
  converted CommonJS) are made again — the package re-added to an empty app,
  dependencies pinned to the recorded versions (`Options::pinned`) — and must
  come out identical; a stale wrapper after a Sluurp change shows here: re-add
  it at its version.

**History** (opt-in per collection: `"history": true` in schema.json, or the
switch in the admin's collection settings; tests `tests/it/history.rs`):
- Every create/update/delete/restore is appended to `_changes` in the write's
  own transaction (the raw row after it, who, when, `reason`). Turning history
  on takes a baseline of existing rows. Roughly doubles write volume.
- Why: `X-Sluurp-Reason` header, `{ reason }` on SDK `create/update/delete/
  restore`, or `reason` beside the requests of `/api/batch`.
- Read: `collection.history(id)` (newest first, each version through the
  collection's view rule and field visibility, with `changes: [{field, from,
  to}]`), `version(id, seq)`, `restore(id, seq)` (an ordinary update, or a
  create if deleted), `changes(since)` (ordered feed, `next`).
- `list({ asOf })`, `/aggregate?asOf=`, and `as of <date>` in the Pages chart
  language read rows as they stood (a date or RFC 3339 time). Not for search,
  nor collections that `extends` users. Cascade deletes are not logged.
- MikroSchool: `grades` keeps history; the mark dialog asks "Why it changed"
  and lists the mark's changes. Admin: record sheet menu → History, a Reason
  box on edits. i18n placeholders in MikroSchool are `{{name}}`.

**Search** (`src/api/es.rs`, test `tests/it/es.rs`): `search=` ranks by BM25
(`_score`, best first unless sorted) and adds `_highlight` (`<mark>`); only
`"searchable": true` fields. `/api/es` is Elasticsearch's REST API over the
same listing/aggregate/record calls (rules, hooks, realtime all apply): Query
DSL → filter string + search words; unsupported queries answer 400, never
approximately. Add new ES features by translating, never by a second store.
Filters take `@@` (FTS words): `org.name @@ "acme"`, `org @@ "x"` (any visible
searchable field), paths up to 4 deep and `_via_`; pair with `expand=org`.

**Server components** (`src/server_jsx.rs`, example `sluurp-examples/server-components`,
test `e2e/tests/server-components.spec.js`), Fresh-style:
- `routes/x.tsx` default-exports a component (may be `async`; so may any
  component under it), props = request context (`params`, `query`, `url`,
  `auth`, `collection()`, …) plus `server` (same) and `data` (from `load`).
  `export const rule = ""` to open it — pages are closed by default.
- It renders with the browser's own JSX runtime and the kit over a small server
  DOM (`client/sluurp-server-dom.js`): effects run once, listeners are dropped,
  observers/matchMedia/storage answer as for an unseen page. Anything a
  component needs beyond that: guard with `IS_BROWSER` (from `sluurp/ui`) or put
  it in an island.
- A component imported from `islands/` is an island automatically:
  server-rendered inside `<sluurp-island src=… props=…>`, props JSON only (a
  function prop throws), JSX children/props kept in `<template data-slot>` and
  passed back on hydration. `client="visible|idle|load"` as a prop.
- Data: `new Sluurp().collection("x").list/listAll/getOne/getFirst/create/
  update/delete/count` works the same in a page, a component and an island (the
  server twin answers in-process as the visitor).
- `"use server"` functions: run in place during a server render (`server` is
  the request context; their `allow:` rule is not checked there), through
  `/api/rpc` from the browser (rule checked; default signed-in only, `"allow:"`
  empty = anyone).
- Each page is bundled by rolldown through the import map and cached until any
  app file changes (~0.4 s first, ~70 ms after in debug).

**Production bundle** (`src/bundle.rs`): with hot reload off (`--no-hot-reload`),
the server bundles each page's module graph with rolldown in the background on
start — through the import map and the server's own responses, so bundled is
what would be served — and pages switch to `/_sluurp/bundle/` chunks once ready
(MikroSchool sign-in: 143 requests become 3). Sluurp's own `/sluurp*` and `/_*`
scripts are never bundled (islands load modules by address). `SLUURP_BUNDLE=0/1`
overrides; e2e servers run with it off, except `e2e/tests/bundle.spec.js`
(`start({ bundle: true })`). Something that only breaks in production: check it
there first.
Chunks are precompressed once (brotli 11 + gzip 9, all cores, ~4 s release for
MikroSchool's 8 MB, in the background after the bundle is live) and served by
`Accept-Encoding` with `Vary`; first load 294 KB (was 358 dynamically). The
release server minifies served modules, so strings become backticks: patterns
over served code must accept backtick strings too (the worker `new URL` did not).
**Budget**: an app's `budget.json` (`{ "first-load-kb": 320, "pages": {
"/signup.html": 140 } }`) limits each page's first load — its entry chunks and all
they import statically, brotli bytes. Logged per page at start (`first load`),
warned when over, and served at `/_sluurp/bundle/report.json`; `bundle.spec.js`
fails MikroSchool over budget (index 287 KB of 320, signup 124 of 140). A heavy
library belongs behind `import()`, not in the first load; raise the budget only
knowingly.
Bundles are kept in `<data dir>/bundles/`, keyed by the app's files, the binary
and `PUBLIC_*` vars: an unchanged restart serves them in ~10 ms. A worker
(`new Worker(new URL("./x.ts", import.meta.url))`) is bundled on its own; any
other `new URL(…, import.meta.url)` is rewritten to its real address. An import
map tag with a CSP nonce is found by `type="importmap"`.

## Rules the owner of this repo holds to

- **Kit components only.** Never native `<select>`, `<datalist>`,
  `title=` tooltips, `confirm()`/`alert()`, or hand-made buttons and
  toggles. Use Select/Combobox, Tooltip, AlertDialog, Button, ToggleGroup.
  Missing an icon? Add an inline SVG (Lucide geometry, 24 viewBox,
  stroke 1.8) to the app's `icons` in `components.tsx`.
- **On a phone the header carries the title.** No large title under it
  repeating the same word; the height goes to the page.
- **Settings screens** (MikroSchool's account, profile, school) are one flat
  frame, full width with snug padding (`content(…, { full: true })`,
  `ms-page-snug`), sections named by a small label on a line
  (`settingsFrame`, `settingsSection` in components.tsx), each setting a row
  — name and explanation left, control right, stacked on a phone, `divide-y`
  between. Not a card per section.
- **Compact.** 13px menus, icon buttons with tooltips in toolbars, no
  labels where the control explains itself, no helper text that repeats
  the label. Don't hold the user's hand.
- **Decide, don't ask.** Take the best reasonable decision and say what
  you chose.
- **Comments explain why**, in plain sentences, like the surrounding code.
  File headers say what the thing is for and what it deliberately is not.
- Commits: one line of what the user gets, no Co-Authored-By trailer.

- An app writes agent tools of its own in `agent-tools.js` at the root of
  its bundle (`src/pages.rs`: `app_tools`, `ask_app`). Called with no tool
  named it answers the list — `[{name, description, input}]` — and with one
  it runs it and answers `{ read }` (what the model asked to know) or
  `{ propose }` (a proposal of kind text, cut, table, rows or colours, which
  the wiki already shows, applies and takes back). It runs in the same
  QuickJS sandbox a function does, as whoever asked the agent, with a `rule`
  export deciding who may; a name sluurp already uses is refused, as is a
  page the caller may not change. MikroSchool's holds read_classes and
  propose_lesson_plan. Test: tests/it/ai_agent.rs, deploying a bundle as
  tests/it/js_functions.rs does.
- `sluurp compile ./app --out app.exe` appends the app to a copy of the
  running binary. Built with `--features desktop` (wry + tao), the result
  opens in a window of its own drawn by the system's web view; the server
  then runs on a thread and the window owns the main one (src/desktop.rs,
  `run_app` in main.rs). Without the feature, or where no web view can be
  made, it opens a browser; `--browser` asks for one, `--no-browser` for
  neither. The feature is off by default because Linux needs WebKitGTK's
  development packages to build it.

## Details

Read the "Details are the design" section of [design.md](design.md) before
finishing any UI: overflow, the spacing scale (label 8 px, fields 16 px,
sections 24 px), alignment, padding, and consistency with the same
pattern elsewhere in the app. The owner notices these, so check them first.

## Checking your work

1. `npx -y -p typescript@5.9 tsc --noEmit -p .` at the repo root (a
   known error in `ui/screens/explore.tsx` is pre-existing).
2. `cargo test -q --lib <module>` for Rust; `cargo build -q` shows warnings.
3. Open the page in the browser pane and look at it — light and dark, and
   at phone width. Drive it with one JavaScript snippet at a time; the user
   may be using the same pane.
4. Exercise the API from the page:
   `const { Sluurp } = await import("/sluurp.js"); const s = new Sluurp();`
   — never sign in with a password on the user's behalf.
5. **Designer Eye pass — always, on every screen, dialog and state you
   touched, before calling it done.** Study proportions, not only presence:
   - Load `const { measure, compare } = await import("/sluurp-measure.js")`
     and run `measure(el)` on the card, the dialog, the toolbar, the row;
     fix until it says "Nothing off." Run `compare(selector)` on things that
     should match (rows, fields, bands, buttons, badges) and make their
     heights, paddings, fonts and radii the same.
   - Proportion: a label, band or heading sits in scale with what is above
     and below it (text 13 between 14s, a band ~¾ of a row's height); icons
     one size within a view; a control no wider than its content needs, none
     truncated for want of room.
   - Consistency: neighbours alike — same height, icon on the same side,
     same hover and focus, same corner radius, same weight for the same role.
   - Balance: equal padding left and right, top and bottom; equal gaps
     between siblings; the same spacing for the same relationship across
     the app (see design.md).
   - Alignment: left edges down a column, a row's items on one centre line,
     numbers right-aligned, a dialog's actions ending at its fields' edge.
   - Shading and colour: surfaces from the theme's tokens only (`bg-card`,
     `bg-muted/40` for a band, `bg-accent` for hover, `bg-primary/10` for a
     tinted icon tile) — no hard-coded greys or new tints; one level of
     shadow; the same state wears the same colour everywhere (red only for
     destructive or failing, primary for the one main action and "now");
     status colours paired with a word. Contrast measured on the real
     background: body text ≥ 4.5:1, muted text still ≥ 4.5:1 where it is
     read, large text and icons ≥ 3:1, in light and dark.
   - One page to another: the same kind of thing looks the same on every
     page — list rows, toolbars, empty states, badges, icon tiles, section
     bands, dialogs' footers. Before finishing, `compare()` the new page's
     rows, bands and toolbars against an existing page's and make them match.
   - Then look: a screenshot at desktop and at 375 px, light and dark, and
     compare it with a sibling screen that already feels right.

## Pitfalls that have bitten

- **A condition rebuilds on everything it reads.** `{open() ? <Box>{post().id}…</Box> : ""}`
  depends on `post` too, so every like heard live draws the box again —
  empty, under whoever is typing in it. Use `<Show when={open()}>`, which
  rebuilds only when the answer flips; a DropdownMenu's `items` are read when
  it opens. Found as "flaky" e2e tests under a full parallel run.
- **Read after joining, not before.** A page that loads a list and then
  opens a socket misses what was said in between. `socket.on("joined")`
  (after each open, once the server is in every topic) and
  `sluurp.social.live`'s `joined` event are where to read it again.
- **A kit `Card` with `className="p-3"` keeps 24px top and bottom**: the
  Card's own `py-6` outranks a shorthand. Write `px-3 py-3`.
- **Files written from Python on Windows must say `encoding="utf-8"`**: the
  default is cp1252, `…` becomes one byte `0x85`, and the server answers that
  module with an overlay error saying it is not UTF-8.
- **`git worktree remove --force` deletes through links.** A worktree whose
  `e2e/node_modules` linked to the main checkout's emptied it; `pnpm install`
  in `e2e/` restores it. Check for links before removing a worktree.
- **An action that finishes late must not undo what came after it.** Applying a
  translation session answered after the next session was opened, and its
  `useSession(null)` closed the new one. Check the state is still what the action
  was about (`if (session.peek() === id)`), let the latest call win (a counter),
  and in an error path act only on the thing that failed and only on a real
  "gone" (403/404), never on any error.
- **Dashboard lists load through `loader(fn)`** (`ui/store.ts`), not `guard`: one read
  at a time, run once more if asked again meanwhile, so an older read can't answer
  last and put the old list back (a feed just made, missing from its table).
- **Entering a presence room asks** (`here` with `ask: true`): whoever is already there
  answers now, not at their next 10 s beat.
- **To reproduce a flake, load the machine on purpose**: busy loops on 3 to 6 cores
  (`new Worker("for(;;){}", { eval: true })`) while repeating the spec. Log what the
  pages do into `page.on("console")` and print it on failure; the trace's action
  timings (`trace.zip`) show whether a step hung or the whole test ran out of time.
- **Set a list only when it differs.** A picker drawn from `sessions()` is
  drawn again each time the same list is set anew (on (re)joining, on any
  record event), closing its open listbox under whoever is choosing. Compare
  before `.set` (`JSON.stringify` is fine for small lists).
- **A reload count belongs to the module, not the view.** A screen can be
  built twice as the page settles; a `version` signal made inside the view
  is bumped by the old copy's dialog while the copy on screen never hears.
  Keep `const marksChanged = signal(0)` at module level.

- A rule cannot look in another collection ("is this pupil the caller's
  child?"). Denormalise: a `readers` text field (the pupil's id and their
  custodians', space-separated) filled by a `beforeCreate/beforeUpdate` hook
  that returns the record, and a rule `@request.auth.staff = true || readers
  ~ @request.auth.id` (`~` against an auth value compiles to LIKE). MikroSchool's
  `grades` do this (hooks/grades.ts); `enrolments` check custody and places
  in hooks/enrolments.ts. Hook `db.get` returns the record, not a promise with
  `.catch`, and `auth` has `id` and `superuser` only — read `staff` from the user.
- The kit Dialog's `onClose` fires only for the user's own dismissals, not
  for `open.set(false)` after a save: a dialog that answers a promise must
  resolve on the signal going false (MikroSchool's `closing(open, answer,
  done)` in school.ts), or its caller waits for ever.
- An update's `record` in a hook may hold only the changed fields: take
  what is missing from `previous` (`record.student ?? previous?.student`)
  and compare only keys present (`k in record`).
- Core code reads collections through the storage API (`list_records`,
  `get_collection`), not `sql_rows` over `sqlite_master` or user tables.
- Switching the signed-in person in an e2e test needs a reload after
  clearing storage; `goto("/")` from `/#/...` is only a hash change.
- A module-level async `computed` that fetches must read `me()` first, or it
  runs once before sign-in, fails, and keeps the empty answer for the whole
  session (MikroSchool's `allClasses`, school.ts).
- Importing a schema into a dev data dir that already has its users fails
  ("already exists in _users"): import a file with all `collections` and only
  the new collections' `records`.

- A kit `Textarea`/`Input` `value={signal}` is one-way: add `onInput` to write back.
- A Dialog created inside a `{() => …}` that redraws loses its reactivity while
  still open; create dialogs once, outside the redrawing block.

- A Dialog's `title`/`description`/`children`/`footer` must be plain
  functions (`children: () => …`), never `computed(...)`. The dialog is
  built on open and taken apart on close; a `computed` made once with the
  screen is no longer being kept up to date by the time the dialog opens a
  second time, so it renders whatever it held as it closed — usually
  nothing, and the dialog comes back empty. This bit the drive's file
  preview: the image showed once per page load.
- The kit's `Dialog`/`AlertDialog` mount themselves; call them, don't
  append their return value.
- A JSX node is one DOM node: reuse it in two rows and it moves. Make shared
  icons functions or `html` templates.
- `app i18n` uses `{{name}}`; a single brace shows up literally.
- Tailwind here is Sluurp's own engine (`src/tailwind`): if a utility does
  nothing, it may be missing there — add it with a test rather than working
  around it.
- Setting a signal inside the `computed` that reads it loops; publish to a
  separate signal read elsewhere (the header reads `shown`, the page sets it).
- A new core table needs a migration; a new collection field in an existing
  project needs `sluurp schema apply`.
- `onDetached` fires when an element is taken out of the page, and a screen
  is sometimes taken out and put back (a route settling, a layout placing
  it). Tie long-lived things — a socket, a timer — to the screen's root,
  never to a list inside it that is rebuilt, and when one view is drawn more
  than once let the last copy out do the closing. A chat that said
  "reconnecting" for ever was its own discarded copies closing the socket.
- `sluurp.socket()` opens at once; an `open` listener attached after that
  is told immediately now, but for a flag that must be right, ask
  `socket.ready` rather than remembering events.
- `e.stopPropagation()` on a `DropdownMenu` trigger stops the menu: it
  listens on a wrapper around the trigger.
- `type="search"` draws the browser's own clear cross beside yours; use
  `type="text"` in a sheet that has a close button.
- An inline SVG beside text in a row sits on the text's baseline; wrap it in
  `flex items-center` to put it on the line's middle.
- Controls beside a bubble are positioned against the bubble (absolute,
  `top-1/2`), not centred on the row — on somebody else's side the row is
  taller by their name.
- Testing in the pane: `pointerenter` does not bubble, so dispatch it on the
  element with the listener; click coordinates are in the screenshot's
  frame, not page pixels — prefer a `ref` from `find`.
- JSX here makes SVG elements only for SVG tag names; an `<a>` inside an
  `<svg>` is an HTML anchor and draws nothing it holds. Use a
  `<g role="link" tabindex="0">` with click and Enter handlers.
- A Dialog's `open` must be a signal it can set, not a `computed` — it
  does not open. Keep a boolean signal beside whatever the dialog is about.
- `i18n.json` is JSON: a key written twice silently keeps the last one.
  Grep before adding a key that sounds generic (`chat.removed` hid a
  different sentence for a while).
- A row of fixed-size icon tabs (`size-9` × 10) overflows a 343 px panel
  on a phone; let them share the width (`flex-1 min-w-0`).
- On Windows Git Bash, heredocs with quotes or backslashes get mangled:
  write edit scripts with the Write tool and run them.
- A dialog or sheet built inside a reactive function (the dashboard's
  `layer.set(() => …)`) re-runs whenever a signal read while building it
  changes. Read starting values with `.peek()`: a rule editor that read its
  value turned "a rule, still empty" back into "anybody" on every change.
- Don't announce a bulk write row by row. Thousands of live record events
  make every listening page redraw thousands of times and freeze. Past a
  handful, send one key-less nudge (`hub.ping`) and let listeners re-read.
- Don't wrap a list's `<li>` in a `<div>` to add behaviour (drag, drop):
  put the listeners and attributes on the `<li>` itself, and for items
  that are `computed`, decorate each element as it is drawn — reading the
  drag signals `untrack`ed there, or every drag move redraws the item.
- A page that "never becomes stable" in Playwright, or whose `evaluate`
  hangs, is usually a busy main thread, not a moving element. Attach a CDP
  session with `Debugger.enable` before it happens, then `Debugger.pause`
  and print `callFrames` — enabling it afterwards hangs too.
- The kit's Button sizes its icons itself (`svg:not([class*=size-])` →
  size-4), more specifically than `[&_svg]:size-3`: write `[&_svg]:!size-3`
  to make an icon smaller inside one. And its `class` is read once — pass a
  string, not a function; toggle state with group-hover or a wrapping span.
- Sluurp's Tailwind is its own engine (`src/tailwind`): when a utility does
  nothing, add it there with a test, as `divide-x/-y/-{colour}` were. To
  see every class the apps write that it cannot draw:
  `cargo test --lib unresolved -- --ignored --nocapture` (most of what it
  lists are ordinary words the scanner picked up; the real misses stand out).
- Never shorten transitions globally (`transition-duration: 0.01ms`): every
  element's default `transition: all` becomes real and draws its first frame
  at the start value — floating panels flash in the corner. Turn them off
  (`transition-property: none`).

## Kit charts

- Bars/lines/areas: `Chart` (`type`, `curve`, `stacked`, `expanded`, `gradient`, `horizontal`, `labels`, `interactive`,
  `tooltip:{indicator}`, `colorKey`, `negativeColor`). Round: `PieChart`, `RadarChart`, `RadialChart`.
- Every other kind as kit SVG: `Histogram`, `BoxPlot`, `Heatmap`, `Candlestick`, `Waterfall`, `Funnel`, `Treemap`,
  `Sunburst`, `Sankey`, `Contour`, `Splom`, `Ternary`, `Parallel`, `PolarBars`; maps `GeoMap` (ISO3 codes), `TileMap`;
  WebGL `Scatter3D`, `Surface`, `Mesh3D`.
- Pitfall: a chart built in `computed(... untrack(draw))` redraws only on width; late data goes in the frame's `watch`.
  Observers in kit components stop with `onDetached(el, …)` — the kit's suite flags leaks.
- Your own chart: `ChartFrame({ draw: (width, show) => svg, label })` with `niceScale`, `valueAxis`, `bandAxis`,
  `hitArea`; `show({ at: {x, y}, title, rows })` snaps the tooltip beside the mark (spring). Motion classes:
  sc-grow, sc-grow-x, sc-draw (pathLength="1"), sc-fade, sc-pop. `Chart` `ranges` morph; `Scatter` `size` = bubbles.
- While editing, follow `curl -N localhost:<port>/_sluurp/hot/feed`: each change's outcome (swap / reload + why).

## Page templates and chart blocks (core `sluurp/pages`)

- Recurring kinds of page are **templates**, not screens. `configurePages({ templates: () => PageTemplate[], fileUnder })`;
  a template's blocks point at its tables as `"#0"`, `"#1"`. `pageFromTemplate` makes tables, views, columns, look,
  cover and starting rows, and files the page in a folder of the template's name. Any page can be marked
  "Use as a template" (`look.template`). Read `templates()` inside `() =>` in dialogs — it is reactive.
- **Chart blocks** (`{type:"chart", text: title, chart:{source, kind, description, mode, query, script}}`).
  Say a chart the simplest way that works — a **sentence**, and JavaScript only when a sentence cannot:
  - `MEASURE [FIELD] [from COLL] [by FIELD | by month|week|weekday|year of DATE | by FIELD every N] [and by FIELD]
    [where FIELD OP VALUE [and …]] [top N] [sorted] [cumulative] [rolling N]`; measures count, percent (no field),
    sum, mean, median, min, max, distinct. `from` may sit anywhere before `where`; after count/percent a bare word is
    the collection (`count grades by subject`). E.g. `mean value by subject sorted`, `count by value every 1`,
    `count by month of date and by kind` (series → stacked), `count by weekday of date`.
  - Linked ids name themselves: `class` → classes, `student` → users (guessed from the field, read as the viewer).
  - Months fill the app's year: `configurePages({ yearStarts: 9 })` for a school; empty months, bins and weekdays stay.
  - JavaScript runs in a worker (2s, syntax errors reported at once) on `rows` and `data.<source>` with helpers:
    count, groupBy, sum, mean, median, std, quantile, month, months, zscore, corr, trend, rolling, cumsum,
    outliers, kmeans, knn, pivot. Return `[{label, value}]`, `{label, a, b}` for series, a number, or
    `[{x, y, label, group}]` for a scatter.
  - A sentence's measure may be an expression of fields: `sum (first_half + second_half) / 2 by month of date`
    (`+ - * /`, brackets, numbers; yes 1, no 0; read by `expression()`, never run).
  - A chart has colours of its own, as a table: `palette`, `saturation` (each unset = the page's) and `mono` (one
    colour, shades for series). Chart colours are ordered by the palette as chosen, not as saturated, and follow the
    page's palette once it settles (120ms) — a slider must not redraw every chart at each step.
  - Axis labels must not collide at 375px — check label boxes, not the screenshot. A heatmap turns on a phone so its
    longer list runs down the side, and a category axis reads top down (`yaxis.autorange: "reversed"`).
  - `kind: "heatmap"` draws a sentence by two fields — `mean value by class and by subject` — as the kit's `Heatmap`
    in the page's colour (one hue, light to dark). When a script keeps recurring, grow the sentence (the DSL) rather
    than write JS; SQL is out while rules are applied inside Sluurp's own queries.
  - Width: a chart block may be `width: "half"` — halves one after another share a row, two at most, from md up; a
    phone stacks them. The row carries the space above (so the handle meets the title), the right one's handle is
    mirrored outside on its right, and in a row charts keep the plain height so the cards match.
  - Every kind is drawn by the kit: `native()` in chart-block.tsx maps result shape × kind:
    one grouping → pie, donut (PieChart), funnel, funnelarea (Funnel), waterfall (change on the one before), polar
    (RadarChart), barpolar (PolarBars), choropleth (GeoMap, ISO codes), treemap/icicle (Treemap), sunburst; two
    groupings → heatmap, contour, surface, image, sankey, parcats (Sankey), parcoords (Parallel), splom, ternary
    (first three series), nested treemap/sunburst/icicle, stack; `values F by G` → box, violin (BoxPlot), histogram,
    candlestick, ohlc; `values F against X` → scatter, scattergl, histogram2d (Heatmap of bins), contour2d; `values Z
    against X and Y` → scatter3d, mesh3d, surface, or places (X lon, Y lat) → geo (GeoMap), map, densitymap (TileMap);
    one number → gauge (RadialChart, three quarters).
    `values FIELD` names its field: `values value by …` reads oddly only because grades' field is called `value`.
  - Kit charts take the page's palette as `colors` (monochrome: shades of the lead); rises and falls take its first two.
    Groups by time sort by their key ("2026-09-21"), never by label ("Apr 20").
  - 3D charts use one WebGL context each: a browser keeps ~16, so a page should not hold dozens.
  - A chart's description says what it shows now: when its sentence changes what it covers (four subjects → every
    subject), change the description with it.
  - Every box on a page sits on the column's edges — banner, callout, table, chart — no `-mx-2` bleed on any one.
  - A script may return any kit chart by name with its props: `{ chart: { type: "BoxPlot", groups } }` (the list is
    `KIT_CHARTS` in chart-block.tsx); drawn in the page's colours at the block's height.
  - Kinds: auto (default), bar, stack, line, area, dot, scatter, number, table. Colours come from the page palette,
    held mid-light (`marked()`); categories (classes, subjects) take a colour a bar, ordered axes (months, weeks,
    weekdays, bins) one colour. Every chart's plot is 200px. A `description` line under the title says what is
    counted, of whom, over what — always write one.
  - The dialog is deliberately small: title, kind, description, one "What to show" box (sentence or JS detected as
    typed, highlighted, previewed after a pause) and three ideas. Don't add pickers back.
  - Kit: `Chart` (bands; nice 1/2/5 ticks, whole steps for counts, labels thinned by measured width, bars ≤ 40px,
    `bandColors`) and `Scatter` (numeric axes, groups, legend).
- **The Pages agent builds charts**: `list_collections` (a line a collection: `grades (5285): student→users, value
  number…`), `read_collection` (sample rows, secrets stripped), chart blocks in `propose_page_text`. Keep what the
  model reads every turn lean — a schema said once, no per-block explanations — and name each new tool's step in
  `pages.agent-step-<tool>` words.
  In the panel a proposed chart is drawn `compact` (no card of its own, 140px plot) and a chart-only proposal is
  tagged Charts; a rate limit's "try again in N seconds" counts down from when it was said; a page's earlier runs
  load with the page, so the ask field offers "Open (N)".
- Charts one after another are a dashboard: the page's own gap between them (`mt-2 md:mt-3`, as the outer padding),
  not a paragraph's pause (`follows`/`precedes` in blocks.tsx). A page's banner and title share the column's edges —
  no bleed past it: on a phone, banner, icon and cards all start 8px in.
- Sluurp's Tailwind cascades as Tailwind does: a shorthand, then an axis or side, then the rest (`tier()` in
  src/tailwind/mod.rs) — `px-0` beats `p-6`, `rounded-t-none` beats `rounded-xl`, `w-4` beats `size-8`. FAMILIES is
  longest-first for the parser only; never order the cascade by it. A new shorthand family goes in `tier()`.
- A row that holds controls is as tall as they are where a finger points: 44px on touch (`matchMedia("(pointer:
  coarse)")` → `h-11`, else `h-8`) — a fixed 32px row overflowed by 44px touch controls runs into the next.
- Something set over a picture (a title on a banner) shares its grid cell (`col-start-1 row-start-1`, `self-end`) and
  the picture has a floor, not a height (`min-h-48`): a taller title grows the banner instead of spilling out of it.
- Dialogs scroll their body only: the kit Dialog is a column — title, a scrolling body (`min-h-0 flex-1
  overflow-y-auto`, 4px of room so focus rings are not cut), footer — so the title and the actions stay put.
- Sheets: a bottom sheet has rounded top corners; the backdrop is `bg-black/50` so the page shows; a titled sheet's
  close sits in its title row, centred on it (a touch screen's 44px target pinned to the corner sits low). A sheet
  that runs its content edge to edge sets `px-0` and pads its title row: `[&>div:first-child]:px-4`.
- `inspect()` also checks **rhythm**: boxes a reader sees stacked in one column (banner, cards, panels), wherever they
  sit in the tree, apart by one gap — a banner 40px above cards 12px apart is flagged; a first box as far from the next
  as from the bar above it (balanced) is accepted. A page's banner sits balanced: on a phone 8 above, 8 below, 8
  between cards; wider, 32 above and 32 below (`sm:pt-5`, `sm:gap-8`), cards 12 apart.
- `/sluurp-measure.js` is designer-eye (`~/dev/designer-eye`, vendored from its `dist/eye.mjs`; change it there).
  `review()` is the whole pass ranked must/should/could: the measurements below plus contrast (against what is
  painted under the text), type (scale, sizes under 12, line length, leading), hierarchy (one primary action,
  heading order) and colour. `sweep([{ name, open }])` runs several screens and says what differs between them
  (header heights, header control heights, title sizes). `designScore()` is the learned opinion, 0–100, and why.
- One call first: `(await import("/sluurp-measure.js")).inspect()` — the open dialog/sheet or the page: viewport,
  paddings' symmetry, what `measure` and `alignment` find, overflow (past the screen or its box, text cut short, a
  fixed/sticky part off screen, sideways scroll), control heights (side by side alike; ≥ 44 on touch) and a census
  without SVG internals. Fix until "Nothing off" (or only what is meant); screenshot rarely, to confirm.
- Designer Eye passes measure first, always: `measure()`, `alignment()` and `census()` run BEFORE any screenshot,
  then the edges and gaps of cards and headers read directly. A screenshot confirms what the numbers found; it never
  replaces them. (Over a page of charts, scope `census()` to the non-SVG parts — SVG internals are noise.) Always
  check 375px too.
- A table for screen readers goes in an `sr-only` **box** — a `<table>` does not shrink to a pixel itself, and a long
  one stretches the dialog or page that scrolls around it into blank space.
- Simulated data for charts: `scripts/mikro-school-year.py` (import one collection at a time: classes, users, grades,
  absences — `sluurp import` takes them alphabetically otherwise).
- `ctx.mail({to, subject, text})` and `ctx.link(path)` in jobs; measure harmony with `/sluurp-measure.js`
  (`census`, `harmonize`, `alignment` — visually hidden tables are skipped).
- Hot reload names each change as it is served: `ui/` → `_/…`, `client/pages/x` ↔ `/sluurp-pages/x`; a stylesheet is
  matched by its exact path first. When a save reloads instead of swapping, read the server's `hot … page reloaded`
  line and fix the naming — a reload closes every open dialog. A dialog opened from a card is owned by itself
  (`collect()`), disposed when it closes, so a redraw of the card does not close it.
- Hot reload wraps kit `.tsx` too: a component result holding signals (a sidebar's `open`/`openMobile`) is passed
  through untouched; the dev overlay counts one error from many `blob:` workers once.

## Pictures: `sluurp/image`

Resize in the browser before uploading; don't send phone photos raw.
`resizeImage(file, {size=1000, square=true, type="image/jpeg", quality=0.85})` turns the photo upright (EXIF), crops it to a centred square, scales it down and encodes it with canvas. It returns a `File`.
`<PicturePicker label busy onPick onError>{() => <Avatar …/>}</PicturePicker>` makes the picture itself the "change" button: hovering dims it and shows an upload disc. `onPick` gets the already-resized file.
A crop step opens first (`cropImage(file)`, drag to move and slide to zoom); pass `crop={false}` to skip it. Pass `{crop}` to `resizeImage` to cut a chosen region.
Put `shrinkPhoto(file)` in front of every attachment upload. It resizes photos to at most 2048px JPEG and passes documents, GIFs and small photos through unchanged. Whether to shrink is decided per upload site, never by a user setting. Chat and the feed shrink; Files keeps originals.
The file input sits beside the picker's button, not inside it (axe nested-interactive).

## Memoising

There is no useMemo: components run once, and `computed` already caches until its inputs change.
A computed that returns a fresh array or object is always "changed". Give it `{ equals: sameItems }` (from `sluurp/reactive`) or your own comparison, so readers don't run again for identical contents.
Create a computed in the component body, never inside a `() =>` JSX child, where it would be remade on every run.

## Loading data, effects, optimistic updates (`sluurp/reactive`, after Solid 2.0)

- **Loading data:** `computed(() => users.getOne(id()))` may return a promise.
  - Reads give the last answer.
  - `.pending()` says a newer answer is on its way; `.error()` says why it failed; `.ready()` says there's been a first answer.
  - An answer overtaken by a newer question is dropped.
  - Show it with kit `<Loading of={x} fallback={<Skeleton />} errored={(e) => …}>…</Loading>`. It shows the fallback until the first answer. After that it dims the old content (`aria-busy`) instead of flashing a skeleton.
  - Prefer this to `signal(null)` + `(async () => …)()` + a loading flag. See pages/classes.tsx.
- **Split effects:** `effect(compute, apply)`. Only `compute` is watched; `apply(value, previous)` runs untracked, so it may write signals without waking itself.
- **Optimistic updates:** `const shown = optimistic(source)`, then `shown.apply(change, promise)`. The guess shows at once. After the promise resolves it's kept until the source changes (a row over sync) or for a second; if the promise fails it's dropped at once. Chat reactions use it.
- **Actions:** `const save = action(fn)` wraps any async function (a `"use server"` one too); `save.pending()`, `save.error()`, `save.result()` say how the last call went. Use it for a button's busy state instead of a hand-kept flag.
- **Server pages navigate in place:** a `routes/` page with no layout of its own gets `sluurp-nav` on its body, so links and forms swap only its content; they still work as plain links and forms without JS.
- **Hawkeye's Data** groups what a part shows: Navigation (the address), Content (collections, API reads, server calls), Local state (top-level `signal`/`computed` of the modules drawing it, read through the hot-reload runtime). Only top-level `const x = signal(…)`/`computed(…)` count as local state.
- **Batching:** writes are batched per microtask already; `flush()` runs the queue now.
- **Reactive JSX is on for every file** (`// @sluurp static` opts one out). What broke it once, fixed at the root: components untracked and written as JSX; props as memo getters and destructured props read as props; `sluurp/ui` and `sluurp/reactive` calls (`computed(…)` in a child) not wrapped, or each run made a new computed and `Loading` never saw it read. Pitfall: a generated object key must be quoted when it is not a plain name (`"aria-label"`), or the page module fails to parse and the screen is blank (MikroSchool's `complain` shows it as a toast, not in the console).

## Tests: smoke, core, full

- Pure client modules (with no imports from the DOM or the server) get unit tests in `tests/client/*.test.ts`, which run with `node --test tests/client/*.test.ts`. Node strips the types, so there is no build step. Example: the chart language, `client/pages/chart-query.ts`.

- In `e2e/`, dependencies are pnpm's (`pnpm install`, under a second; `packageManager` in `package.json`). Run `pnpm smoke` (~5 s), `pnpm core` (~15 s) or `pnpm test` (about 42 s, 8 workers on 16 cores; must stay under 2 minutes).
- Tag a test `@smoke` with `{ tag: "@smoke" }`.
- Each worker boots its own MikroSchool server: the `shared` fixture, with `baseURL` pointing at it. Import `test` from `../support/fixtures.js`, not from `@playwright/test`.
- Never `waitForTimeout`. Wait for the state itself: no `.animate-pulse` or `[aria-busy=true]` left in `#page`, or `a.or(b)` for either of two outcomes. Before an axe scan, park the pointer (`page.mouse.move(0, 0)`) and wait for finite animations to end over two frames (`document.getAnimations()`): a row fading in, or hovered, fails contrast. The one exception is proving that nothing happens (the hot lab: no reload after adding a file), where a short wait is the test.
- A server a test starts binds port 0 and the harness reads its address from the `API http://…` log line (`support/server.js`). Never probe for a free port and hand it over: under a full parallel run another worker's server takes it in between.
- A long test that drives two browsers (translations, the hot lab) sets its own `test.setTimeout(60_000)` or more: under load one page load can take 9 s, and 30 s runs out mid-test. A step that fails with "Target page … has been closed" is the test's time running out, not that step.
- `retries: 0` on purpose. A flake is a defect, often in the app (a view drawn again under the user, a read made before the socket joined). To chase one: loop the **full** suite (`--repeat-each` on one file rarely reproduces it), stop at the first failure, and read `test-results/<test>/error-context.md` (the page snapshot at the failure) before the next run deletes it. It is fixed when a dozen full runs in a row pass. Stop preview servers first: a full run beside one fails now and then from load alone.
- `expect.poll(() => page.evaluate(…))` across a reload throws "execution context was destroyed" instead of retrying: add `.catch(() => null)` so a poll that lands mid-reload counts as "not yet".
- The server's log colours its words (`\x1b[32mhot\x1b[0m`): strip `/\x1b\[[0-9;]*m/g` before matching lines in `app.log()`. The hot lab prints the server's `hot …` lines when it fails, so a surprise reload names its change.
- How flaky the suite is depends on how busy the machine is: judge a fix on a quiet machine, and compare run times (about 36 s is normal; 50 s means something else is loading it).
- e2e servers run unbundled (`SLUURP_BUNDLE=0`); `start({ app, bundle: true })` for one that is bundled, as `bundle.spec.js` does. Something that works in dev but not in production: reproduce it there.
- `pnpm test` uses whichever of `target/debug` and `target/release` is newer; `SLUURP_BIN` (absolute path) overrides it.
- The app's page area is `#page`, a box inside the one `<main>`.

## Page frames, search, switches

- A list page is one kit `ToolbarCard({ toolbar, children })`: search, tabs and filters on top at 12px padding, a line, then the list. Pages, Users, Files and Finances all use it.
- A search box is kit `SearchInput({ label, value })`.
- A page with no toolbar goes in MikroSchool's `mainCard(children)`.
- Never nest a card in a card: a page's cards have a plain border and no shadow.
- `Switch({ icons: { on, off } })` puts the icon in the thumb and is sized in whole device pixels. Don't place an icon beside a switch.
- Ctrl+K (discover.tsx) has scope tabs. Tab and Shift+Tab cycle them.

## Server functions and stores

- `"use server"` as the first statement of a function in a page runs its body on the server, in the functions sandbox, as the caller.
- `server` is the context (`server.collection(...)`).
- `"allow: <rule>"` changes who may call it. The default is anyone: the function acts as the caller, so the collection rules still hold. Superusers always pass.
- `return server.live(collection, { filter, sort, expand })` from a `"use server"` function: the browser gets a function reading rows kept current by sync (as the caller, under the rules); rendered on the server it reads the rows as they are. Promises anywhere in a result are settled before it's sent.
- Calls made while a server page renders are recorded by `path|name|devalue(args)` and handed to the browser in `<script id="sluurp-calls">`; `sluurp/rpc` uses them for the first draw only (dropped at the first pointerdown/keydown or 3 s after load). Identical calls in flight share one request.
- The body runs alone: no imports from its file.
- Its arguments are checked against its parameters' types before the body runs (`src/ts_schema.rs` reads the file's own `type`s/`interface`s as JSON Schema; `rpc::Found.checks`). A mismatch is a 400 naming the part (`order: o.size should be "s" or "m", not text`). A type from another file, a generic or `any` is `{}` (anything). Dates may come as ISO strings and arrive as `Date`; a plain JSON or form call gets `"3"` → number, `"on"` → boolean. So type the parameters: that is the validation.
- Each is also `POST /api/rpc/<file>/<name>` with arguments by name (`rpc::arguments`), and listed in `/api/openapi.json` with its input schema (`rpc::all_in`, `openapi::server_functions`).
- Its `/** doc comment */` is what a model is told it does: `assistant({ …, tools: [bookRoom] })` (`sluurp/ai`) gives the model the app's server functions; the browser sends only `{path, name}` (stubs carry `__sluurpServer`), the server describes and runs them as the caller (the ai plugin's `/api/ai/chat` through `ctx.serverFunctions`), up to 8 rounds, the answer whole (not streamed).
- Types as data: `schemaOf<T>()` and `mock<T>()` / `mock<T>(n)` from `sluurp/schema`, and `ai<T>(system, prompt)` in server code, get T's schema when the file is served (`ts_schema::fill`, before types are stripped). T must be declared in the same file. `mock` is seeded (same values each run), plausible by field name (name, email, price, date…). A model's JSON is read leniently (fences, words around it, trailing commas), fitted to the schema (`ts_schema::fit`), and asked for once more with what was wrong.
- Arguments and return values of a `"use server"` call travel as devalue (`sluurp/devalue`): a Date, Map, Set, BigInt, RegExp, URL, `undefined` or a repeated object arrives as itself. So do a server component's island props (`encoding="devalue"`). Rows from the API and sync are still plain JSON, where dates are strings.
- Functions, hooks, views, jobs and agents may import the app's own modules by relative path (`../lib/marks.ts`, `./room`, a directory's `index.ts`). Each is bundled with rolldown into the one module the sandbox runs (`src/server_link.rs`). Bare specifiers are left as they are. A file in `agents/` without `export const watch` is a helper, not an agent.
- Functions, jobs and agents run on an event loop (`webapi::Reactor`, a task on `webapi::SCRIPTS`, one worker per core). `fetch` returns at once, so `Promise.all` runs requests side by side, and `response.body` is a `ReadableStream` read as it arrives. The 5 s budget counts JavaScript time only: waiting on fetch or timers is free. Awaiting a promise nothing can settle fails at once ("nothing is left to settle"). A client that disconnects cancels the call. Host calls that touch the database run under `webapi::blocking` (`block_in_place`); never call `handle.block_on` bare from a host function. Hooks and views have no reactor: their `fetch` waits in place with a 5 s timeout.
- Form actions: `<form action={save}>` with a `"use server"` `save(fields)` in a server page renders a POST to `?_action=save`; `routes::act` runs it and answers with the page drawn again (single flight, `X-Sluurp-Url` says the clean address); without JS a success is a 303. The page gets `action: { name, ok, error, result, fields }`; return `{ redirect }` to move on. In islands the client JSX runtime calls the function and fires an `action` event.
- Server library beyond the web's: `Sluurp.files` (in the DB, `_fs`), `Sluurp.disk` (real files in `<data>/disk/<project>` or `SLUURP_DISK`, confined), `Sluurp.wasm` (Wasmtime: `compile`, `call`, `run` for WASI), full `crypto.subtle` but AES-KW (`src/subtle.rs`). Host-call time doesn't count against the 5 s JS budget.
- `plugins/*.ts` in an app: `export const extensions` + `transform(source, path)` → a module (JS/TS/JSX), for dev and the production bundle (`src/plugins.rs`).
- A plugin's docs are its `docs/*.md` (front matter `title`, `description`, `order`; pictures beside them, inlined): shown on its Marketplace page, read in the admin's Help (`#/help`, from the installed copy) and by agents through the MCP's `help` (`/api/help`, `/api/help/<plugin>/<page>`, superuser; `src/help.rs`). Safe HTML only: raw HTML and scripts drop to their words, except `<sluurp-island src="name">` on a line of its own, drawn from the plugin's admin extension `export const islands = { name: Component }` (Sluurp's own docs, embedded from the website's routes/docs by build.rs, turn islands into a "Try this part on sluurp.org" link). Say in them how to set the plugin up in the admin and how to use its client API in an app; check every API name against the plugin's `client/*.d.ts`, not memory.
- Server code calls installed plugins: `import pg, { query } from "plugin:name@^1"` is rewritten (`linking::plugin_imports`) to `Sluurp.plugin("name@^1")`; every function is async, args/answers cross as data (`BigInt`, `Date`, `Uint8Array`, decimals as strings survive). A JS/TS plugin's exported function runs in the plugin sandbox (it may `import x from "./engine.wasm"` → `Sluurp.wasm.compile`d module: `.call(fn, …nums)`, `.run({stdin})`). A plugin with `"run"` in plugin.json/lock is a program (`src/native_plugins.rs`): CBOR frames over stdio, `{id,method,params,tx}` → `{id,result|arrow|error}`, `begin/commit/rollback`, `.transaction(async tx => …)`, open tx rolled back when the script ends; needs `SLUURP_NATIVE_PLUGINS=name`. Builds in `bin/{platform}/` (`linux-x86_64`…); install fetches only this machine's; `src/` isn't released. Go SDK + examples (kv, wordcount, jseval) in SluurpHQ/plugins.
- `Sluurp.uuidv7()` for time-ordered UUIDs.
- Plugin server code (`plugins/<name>/functions/*.ts`, at `/api/fn/<name>/<fn>[/rest]`) and `routes/*.ts` API routes: `export default router().get("/:id", h).patch(...)` or method exports (`export function DELETE`). `throw new HttpError(400, "…")` anywhere answers with that status; a host call refused (a rule, not found) throws an HttpError with its own status. `export const runAs = "system"` acts as the system; the caller is still `ctx.auth` (check it yourself: `ctx.rule(rule)` passes?, `ctx.ruleError(rule)` compiles?). Also: `ctx.setting("<plugin>.key")` (its own only), `ctx.collections.get/create/update/delete` (system), `ctx.documents.log/list/clear("_<plugin>…", id)` (a document's change log, e.g. versions), `ctx.now()` and `ctx.newId()` (the server's clock and ids: fixed in tests), `ctx.limit(key, n, s)`, `ctx.request.ip`, `ctx.ai.ready()`.
- More for plugin and system code: `ctx.request.headers` (lower-case, never credentials); answer `{ status, body, headers }` (a 304 goes empty; a text body with its own content-type goes as text); `ctx.setSetting("<plugin>.key", text)`; `ctx.collection(name, { as: "anyone" | "caller" })` for reads as somebody else. A plugin's `plugin.json` `"fetch": ["localhost"]` lets its code fetch those private hosts (installing it allows them). Admin extensions also export `Preferences` (a section of Preferences), `HeaderTool` (a button in every screen's header), `sidebar {takes,pick,active,drag}`; a plugin's admin code imports the admin's own modules as `sluurp/admin/<path>` (same instances), and a plugin's browser files are `sluurp/<plugin>/<file>.js` even with no index. Core asks plugins by convention (`src/plugin_calls.rs`): `model.ts` (the app's model), `site/head.ts` `{origin,path}`→`{title,tags}`, `site/sitemap.ts`, `site/feed.ts`, `mcp.ts` (LIST→tools with `read:true`; CALL→`{text|error, undo?:{tool,args}}`), `migrate.ts` (a migration doc's section named for the plugin). Plugins' `queues/` and `jobs/` run as `<plugin>/<name>`. A plugin's `hooks/_all.ts` and `hooks/<collection>.ts` run before the app's own on every write (same hook ctx, plus `ctx.rule(text)` as the writer and `ctx.reject(message, 409)` for a conflict). A plugin keeps live rooms `<prefix>:…` with `rooms/<prefix>.ts` (asked `JOIN {topic}` as the joiner; an answer under 400 lets them in) and speaks in them with `ctx.realtime.emit(topic, event, data)` from an HTTP call. Files: a request body that is not JSON or text is held by Sluurp (`ctx.upload` is `{ type, size }`, the bytes never reach the script); `ctx.blobs.keep(key)` keeps it as the plugin's (within the caller's allowance), `ctx.blobs.size(key)`, `ctx.blobs.delete(key)` (`key/` deletes all under it), and `return { status: 200, body: ctx.blobs.answer(key), headers }` sends it back as its type. In `sluurp/test`, `api.put(url, { data: new Blob([...], { type }) })` sends a file. An agent in server code: `ctx.ai.step({ system, messages, prompt?, results?, tools })` is one turn → `{ messages, text, calls: [{ id, name, input }] }`; run the calls, step again with `results: [{ id, content }]` until there are none. A caller asking `Accept: application/x-ndjson` gets each `ctx.write(value)` as a line as it is written and the returned value last (a throw becomes `{"type":"error"}`). `ctx.app.call(file, body)` runs an app's own server file as the caller (how a plugin lets an app add to it: the Pages agent asks `agent-tools.js`); `ctx.collections.list()` gives every collection's definition. An answer object needs `body` to be read as `{ status, body, headers }` (`{ status: 204, body: null }`). Realtime to people, wherever they are: `ctx.realtime.message(people, message)` (a `message` frame), `ctx.realtime.emitTo(people, topic, event, data)`, `ctx.realtime.online(person)`; `ctx.appName`. A plugin's `rooms/<prefix>.ts` also answers `MEMBERS { topic }` (`ctx.method === "MEMBERS"`): who end-to-end keys for `<prefix>:<id>` are sealed to. Grouped counts in SQL: `ctx.collection(n).aggregate({ group: "a,b", op: "count", filter })` → `{ groups: [{ key: [...], value }] }`. Import and migration sections named for an installed plugin (`pages`, `conversations`) go to its `migrate.ts` after the records, `$id_` placeholders resolved. `.ts` migrations may import the plugin's code. Lists take `skipTotal`; a filter of one field's values (`a = x || a = y`, `a in (…)`) sorted by one field reads per-value index ranges when an index leads with `(a, sort)` — give feeds that index, and the sort field its own. Never filter, sort or compare in JS: say it in the filter. Server code's writes skip collection hooks (realtime and history apply).
- `plugin.json` (a plugin's manifest, shipped with each release; what the server reads at run time): `deps` names plugins by bare name (`"billing": "^0.1.0"`, `"acme/plugins:invoices": "^2"` from another registry the app has added) and packages as `sluurp add` takes them (`"npm:@chenglou/pretext": "^0.0.9"`, `"jsr:@std/path": "^1"`, a URL, `"font:Inter": ""`); installing settles the whole graph first and refuses a clash or a missing one, then vendors the packages into the app. `routes: [{ base: "/api/billing" }, { base: "/api", paths: ["shared/*"], fn: "api", maxBody: 10 }]` claims addresses for `functions/<fn>.ts` (router sees the rest after base; Sluurp's own routes win; longest base first) — core names no plugin. `takes: ["feeds"]` claims import sections of other names. Listing: `description`, `license`, `commercial` (`free` | `pro`: included with a business licence | `separate`: always bought; with a `price`, released sealed), `kind`, `category`, `keywords`, `icon`, `homepage`, `author`. `main` only for a server-side module (file types, exports) — never browser code (`client/index.ts` as main broke the server's plugin loader). A release needs `## <version>` in the plugin's CHANGELOG.md; `media/` (pictures, short videos) is listed for the Marketplace, not installed.
- A plugin's part of the browser SDK: `client/sdk.js` does `Sluurp.extend("billing", function () { const client = this; return { … }; })`, imported by its `client/index`; types in `client/sdk.d.ts` as `declare module "sluurp" { export interface Sluurp { readonly billing: BillingClient } }`. An app imports `plugin:billing` (side effect) in each file that uses `sluurp.billing`. Bare plugin imports (`plugin:x`, `sluurp/x`) are served at one versioned address, and named so in the import map: never import a plugin under two names expecting two modules.
- Plugin islands: `<sluurp-island src="forms:form">` loads `plugins/forms/islands/form.js`.
- Admin extensions (`admin/*.tsx` of the app or a plugin): `default` (a screen, unframed; `export const frame = true` for the admin's bar), `Block`, `Action`, `Bulk`, `Tool` (collection toolbar), `Strip` (a row over the records), `Editor` (opens its collections' records instead of the sheet), `badges` (counts by collection), `count` (beside its own screen), `labels` (collection names for people), `collections` (list or a function). Build them from `sluurp/admin`: `Header`, `PageContent`, `Sheet`, `Empty`, `Choice`, `ask`, `toast`, `layer`, `loader`, `guard`, `api`, `icons`, `tr`, and the sheet's `inputFor`, `FieldLabel`, `MediaField`, `openRecord`, `recordBlocks`, `recordActions`, `reloadExtensions`. A changed extension is read again in place, not by reloading the admin.
- One record per key (seen rows, preferences): `ctx.collection(n).upsert({ person, feed }, { at })` with a unique index on the matched fields — never list-then-create, two requests at once collide (409).
- Payments for a plugin: `ctx.payments.start(...)` stores purpose `plugin:<name>`; when paid, the plugin's `queues/paid` gets `{ payment, ref, … }`. Imports: a section no installed plugin takes is refused; `$comment`/`//` keys are comments.
- The Marketplace is the `marketplace` plugin over core's `/api/plugins` (catalog `?fresh=1`, `/install {specs}`, `/remove {names}`, `/update`, `/registries {add|remove}`, `/<name>/<version>/<path>` for README and media); installs into an app served from its folder and runs the new plugins' migrations.
- Editor types: `.sluurp/tsconfig.json` (made while serving, kept current) points at Sluurp's checkout when run from it, else at copies from the binary; an app's tsconfig.json extends it and lists no `.sluurp/types` files itself.
- The CMS is the `content` plugin (sluurp/content, editor sluurp/content/editor.tsx, drafts in `_content_drafts`); the block editor is the `blocks` plugin (sluurp/blocks). Neither is core any more.
- A collection's `number` field is a REAL in SQLite: read it from SQL with `as_f64`, never `as_u64`/`as_i64` (Pages' board journal broke on that).
- Markdown pages: `{{ expr }}` from frontmatter (`round(x, -2)`, `ceil`, …), code left alone (`markdown_pages::fill`).
- Logs: `SLUURP_LOG_FILE` (JSON lines, daily, 14 kept), `SLUURP_LOG_FORMAT=json`; requests are `sluurp::http` events. The e2e harnesses find the server by the banner line `API: http://localhost:<port>/api/`.
- `store(initial)` gives `[state, setState]`. The state is tracked per property, and `setState(draft => …)` changes a draft.
- `projection(fn, initial)` is a store derived from other signals.
- `Loading` without `of` finds the async computeds its children read. `errored(e, retry)` gets a retry, and the content comes back once a source answers.
- `<Reveal order="sequential" | "together" | "natural">…</Reveal>` orders the `Loading`s in it.
- `class` accepts lists and `{ name: condition }`.

## Sync and agents

- `sluurp/sync`: `new Sync(sluurp)` opens one WebSocket (`/api/sync`).
  - `sync.shape(collection, { filter, store, asOf })` sends a snapshot first, then every row that enters, changes or leaves the shape. Each row is read again as the client, through the collection's rules.
  - The default store is plain memory. Writes show at once and are taken back if the server refuses them.
- **Answered in the browser first:** a list whose filter only adds `&&` conditions to one the page holds (and is ready) is filled at once from those rows. Filters are checked in the browser as SQLite does (`matcher` in sluurp/sync); relation paths, `@request` other than `auth.id`, and mixed types are left to the server. Created and updated rows join and leave every list whose filter takes them, before the server answers.
- **Ready:** `live(…).ready()` and `liveRow(…).ready()`. Show "none" or "not found" only when it's true. `liveRow` of a row no list holds asks for it on its own. `live(…).error()` says why a list was refused.
- **Windows:** `live(c, { sort, limit })` keeps the first rows current, and the server sends only what changed in the window. Use `hasMore()` and `loadMore()`. Use a window for feeds and inboxes rather than a whole collection; a list without a limit stops at 20,000 rows.
- **Relations the other way:** `expand: { comments_via_post: { sort: "-created", limit: 3, filter } }` gives each row its own comments, kept current in synced lists. A filter can start there too: `comments_via_post.author = "x"`.
- **Loaded on intent:** the lists an address reads when it opens are noted per person. A link to that address the pointer rests on starts them loading. Nothing to write; `data-preload="false"` opts a link out.
- **Inspector:** the admin's System screen, under Synced lists, shows each list's rows, its cost, and how it is read (index, whole table, or sorted after reading). `GET /api/sync/connections` gives the same. A slow list (red) needs an index on the fields it filters or sorts by.
- `sluurp/sync/sqlite`: `openSqlite()` keeps the synced rows in SQLite in the browser.
  - Pass `db.store(name)` as a shape's store, then read with `db.live(sql)`.
  - A shape with `asOf` syncs once into `name@date`, and local SQL can say `FOR SYSTEM_TIME AS OF`.
  - Import both modules dynamically, from the page that needs them. A static import puts SQLite into every page's first load and breaks the bundle budget.
- In a browser page, `collection.listAll({ filter, sort })` is answered from a sync shape kept for the session: a screen opened again makes no request. Just after a write from the page, the next read goes to the server. `sluurp.syncedReads = false` turns it off.
- Row-level reactivity: every synced row has one signal, shared by all shapes that hold it. `live(collection, { filter, sort })` reads a list reactively; `liveRow(collection, id)` (or `sync.row(collection, id)`) reads one row. What is worked out from a row is worked out again only when that row changes. The row must be in a shape the page holds.
  - A memoised `computed` made while something is drawn belongs to that drawing and dies with it: make shared ones inside `untrack(() => collect(() => computed(…)))`.
  - Example: `sluurp-examples/sheet` (cells are rows, formulas recalc per changed row, in every browser; `e2e/tests/sheet.spec.js`).
- Loading, as the engine does it (don't hand-write what it does):
  - Libraries are pre-bundled in development (`src/deps.rs`), the app's modules served at `?v=<hash>` and cached for good (`src/versions.rs`).
  - An import of components only drawn in a branch (`cond ? <X/> : ""`, `&&`, `if`), never used as a value, is rewritten to load on first draw (`src/lazy.rs`, `sluurp/later`). Keep what every page draws unconditional, so it is in the first frame.
  - `sluurp.kept(key, load, apply)` draws from the browser's last answer, then refreshes. Every `computed` is lazy: worked out when read, and only if what it read changed, so a module-level async value asks the server only once something reads it (`{ lazy: true }` is still accepted, and changes nothing). Reads are always current, right after a write. A computed that answers with a promise, or that builds DOM it owns, keeps itself current once read. Overlays (Dialog, Sheet, popovers) end what they built when they close: build their content inside them, not in a computed made outside.
  - Load a screen's data only where it is shown: the Pages `immersed` signal says a page is read alone (no sidebar, no header).
- Agents live in `app/agents/*.ts`.
  - An agent file says `export const watch = { collection: "…" }` and `export async function act({ change, server, ai, agent })`.
  - `act` runs once for each change, in order, in the functions sandbox, as superuser. The file is read again for each call.
  - `ai(system, prompt, schema)` returns JSON, or `null` when no model is set up. Always have a fallback.
  - An agent must ignore changes written by itself (`author === "agent:" + agent`), or it will loop.
  - What an agent writes is announced like any other write, so other agents and the pages that are open see it.
  - Agents start with `serve`, once. A collection created later needs the server restarted before its agents hear anything.
- Example: MikroSchool's study room (`pages/study.tsx`, `agents/tutor|scribe|coach.ts`, collections `study_events` and `study_facts`).

## Server pages: .tsx, .md, layouts

- `routes/**/*.tsx` and `routes/**/*.md` are pages. They need no declarations.
- A site with Markdown pages gets `/llms.txt` and `/llms-full.txt` for free, and each page's source at its URL plus `.md`. `routes/_llms.md` is the intro (title, one-line summary, how to use it), and its `sections: [...]` sets the section order. Give every page a `description`, since it becomes the index line.
  - A page is public unless it exports a `rule`. It reads data as the visitor, so collection rules still apply.
  - Its title is its first `<h1>`, unless `load` (or, for Markdown, the frontmatter) gives a `title`.
- A Markdown page's frontmatter is its data. Its body is rendered on the server (`src/markdown_pages.rs`):
  - tables, task lists, smart punctuation, and headings with ids;
  - code fences that take `title="…"` (a file name), `label="…"` (any caption, for code side by side in `<div class="compare">`), `src="…"` (a file shown as it is) and `try` (editable and run beside the code: the built-in `sluurp/try` island, `export default` drawn in a frame with the page's styles; `POST /_/try.js` compiles), with comments dimmed;
  - raw HTML kept, so an island is just `<sluurp-island src="name"></sluurp-island>`.
- Layouts nest by folder: `routes/docs/_layout.js` wraps the pages in `routes/docs/`, inside `routes/_layout.js`.
  - Each layout gets `state.content`, `state.data`, `state.url`, and `state.pages`: every Markdown page under its folder, with its `url` and frontmatter, sorted by `order`, then by title.
  - Build sidebars from `state.pages`, not from a hand-kept list.
- In a layout's `html` tag, a `.map()` of nested `html` results renders at any depth.
- Code is highlighted on the server (`src/highlight.rs`), for ts, tsx, js, json, html, css, sh, sql, http, yaml and rust. Markdown fences use it by their language. A server component calls `highlight(code, lang)`, which returns `[[class, text], ...]`. The classes are `k`, `s`, `c`, `n`, `f`, `t` and `y`, and the app's stylesheet colours them.
- The Sluurp website lives in `website/` and is built this way. Update its Markdown docs (`website/routes/docs/*.md`) with every feature. Preview it with the `website` launch configuration on port 8095.

## One-file apps: "use client", schema in the file, cursors

- A route that begins with `"use client"` is drawn on the server and then hydrated as one island.
  - Its default export gets `{ data, query, params }`.
  - The browser is sent the file itself, with `"use server"` bodies removed, so keep secrets out of it.
  - `refuse_server_code` lets only such routes through `routes/`.
- `export const schema = { name: { fields: { title: "text!", ... }, rules: "" | {...} } }` in a route is read as a literal (`src/inline_schema.rs`) and applied at `serve` start, with `schema.json`. `serve --public` applies both, additively.
- A page without a `_layout.js` still gets `/_/theme.css` and `/_/tw.css`.
- A route that fails renders an HTML error page. In development, hot reload brings the page back once the file is fixed.
- `sluurp/cursors`: `liveCursors(topic, { over, name })`. With `over` (an island passes its element, the second argument it is called with), cursors are shared and drawn only while inside it.
  - Positions are sent over `/api/ws` `emit`, at most once a frame, and eased on every frame.
  - The colour is picked from the tab's id; a remote colour is only accepted as a hex value.
  - Topic `collection:*` = the whole collection; anyone who may list it may join.
- Multiplayer: `new Sync().shape(...)` in the browser (`IS_BROWSER`, imported dynamically) and `shape.create/update/delete`.
- Example: `sluurp-examples/todos/app/routes/index.tsx`, the whole app in one file.


## Static sites: `sluurp static`

`sluurp static --public DIR [--public NAME=DIR] --out dist` runs the app locally and crawls it: pages to `path/index.html`, every script, stylesheet, island, import-map target, module import and font beside them; TS modules saved as `.js` and remapped through each page's import map; a `.nojekyll` for GitHub Pages. Islands that only draw still work; the API, sync, server functions and cursors do not. `--base repo` for a site served from a folder (a project's GitHub Pages): root paths in HTML attributes, CSS `url()`/`@import` and import-map values move under it, and each import map gains the root's folders (and twins of its path keys under the base), so module imports and `import()` of islands follow without touching JS. Code that builds a root path from a string is not seen: resolve it with `new URL("../x.css", import.meta.url)`. In Git Bash write `--base repo`, not `/repo/`, which MSYS turns into a Windows path. A stylesheet or module added only from code at runtime is not seen by the crawl: seed it in `main.rs` (as `/_/typeset.css` is). Islands are `display: contents`, so scroll to their first child, not the island, when testing.

## Apps from git: `--public <URL>`

`serve`/`static --public https://github.com/owner/repo[/folder][@ref]` (or `…/tree/<ref>/<folder>`, `git@…`, any `….git`) clones into `./repo` with `git clone --depth 1` (the machine's git, so private repos work), or updates an existing clone (fetch depth 1 + reset, skipped with a warning if it has local changes). Without a folder: the repo, or its `app/` if the repo has no `index.html`/`routes/`. Shorthands like `github:` are deliberately not accepted. See `src/git_source.rs`.

## Stories (admin Components screen)

Kit stories are CSF 3 files beside the component: `client/kit/<name>.stories.tsx` (default export `title: "Group/Name"`, `component`, `args`, `argTypes` only for choices `{control:"select",options}`, `parameters.docs.description.component`, optional `render(args,{loaded:{rows}})`; named capitalised exports are stories `{args?, name?, render?, play?}`). Found by name via `/_/stories.json` (kit route allows `x.stories`); no index. `{control:"collection"}` feeds real rows. A component's tests go in `name.tests.tsx` beside its stories: each export `{ play }` is the play of the story with the same export name (`withTests` in `ui/stories.tsx`; the index says `tests: true`), so the Docs' examples are never edited to add a test. Every new kit component gets a story file; sluurp's `e2e/tests/ui-kit.spec.js` draws them all. Titles are Title Case ("Forms/Date Picker"); `parameters.order` places one within its group. Story renders are plain JSX with `prop={args.x}` (Docs writes them as attributes, shows only what the story gives, and prints imports + markup, no export default). An app's own `*.stories.tsx` (in the app at / or a mount) appear under Custom after the kit's, with props from its source (extending kit Props works) and imports from its own file. Palettes people choose: `PaletteEditor` (value signal or null for the fallback, fallback, onChange, saturation + onSaturation(v, resting), paint, resetLabel), as Pages and MikroSchool settings use. Tables of records: `SmartTable` (columns {key,label,type,format,align,cell,filter,values,width,minWidth,hidden}; toolbar/search/start/actions, footer, resizable/reorderable/hideable, selectable, rowActions, pageSize + paging "pages"|"infinite" + loadMore, look/storageKey); its sizing/sort math is `sluurp/kit/table-layout.js` (fitWidths, planResize, sortRows), shared with Pages. Admin screens are built under `untrack` (the shell builds them in a reactive fn, so reads while building redraw the whole screen). Admin theme styles `aside`/`main` globally: use divs inside screens. Motion is vendored (`import { animate } from "motion"`), for motion-enhanced kit components (NotificationStack).

## Hawkeye (`ui/screens/birds-eye.tsx`)
- One live site: `live()` is the widest real frame (the only one in a single view); the tree, Data, Graph and pins read it. A single view resizes one frame, never reloads. In Multi, a frame whose `data-src` marks equal the live one's becomes a mirror (`srcdoc`, the live body copied on each change, no scripts; its presses, typing, hover go to the real frames via `whereOf`/`findIn`); a different layout (JS-chosen, e.g. sidebar vs tab bar) stays a real frame driven by events. Hawkeye's own marks (`__be-*` ids, `data-be*` attributes) never count as page changes.
- Synced across frames: the pointer as a dot, hover looks (the page's `:hover` rules copied for `[data-be-hov]`, also in the Playground's Multi), clicks, keys, typing, scroll. Nothing matched while a button is held (middle-drag must stay smooth).
- Graph pins: a hover preview pinned after a second is a portal (clicks and keys made on the site as a person's would be, redrawn on change, focus and caret kept); what a press opens (dialog, menu) pins beside it, kept open on the site until its pin closes. Shift+wheel zooms a pin (CSS `zoom`, content scrolls under a fixed header); Shift+middle click is 100% on every canvas and pin.
- The screen's state is in its address (`#/birds-eye?page=/about&view=graph&width=390&tab=data`), not prefs; links out of the site are a Navigate to toast.
- A pitfall: event targets may be the document or a text node; never call `.closest` without checking.
- Mirrors group by layout: a frame mirrors the widest real frame with the same marks (every phone one copy, every tablet one), so few app copies run (each real copy is heap the browser's GC walks: many made middle-drag stutter in Firefox).
- Only the frame worked in writes (`oneWrite`: its fetches go; another frame's same method+address within 3 s gets that answer). Toggles (`[aria-expanded]`, `aria-pressed`, `data-state`, checkboxes) are matched by state (`toState`), not re-clicked; an open/shut toggle changed by the person however (a sidebar's edge dragged) is synced by a MutationObserver after their own input. Replayed clicks never `focus()` in other frames (it steals the keyboard). What a click reaches is looked for until seen (1 s: a sheet slides in), a menu item after its menu (`lastToggle`) is opened again there.
- Hover looks: the page's `:hover` rules, from `document.styleSheets` and `adoptedStyleSheets` (runtime Tailwind; `sluurp:styles` is dispatched when it adds some), copied for `[data-be-hov]`. Same in the Playground's frame script.
- Pins: a press on an icon goes to its button (`closest(button,a,[role],…)`); previews sit among `display:contents` copies of their parents (context rules hold), collapsed parents copied expanded; resize by the corner (snaps like frames: a device within 14 screen px, else Custom on 16 px), laid out again at width and height (a dialog keeps its height; its room is 24 px, pads 48); menus open bare over the pin under what was pressed.
- Graph cost: only the pointed node's lines animate (`.be-dash` static, `.be-flow` only when `moving(e)`), a two-way flow is one line until pointed at. Pointing and lighting both go by where a line is drawn (`shownAs`: a folded component's lines are its group's); the pointed node wins over the picked one (`hot() ?? locked()`); the rest turn `var(--border)` gray (faint colour stacked back to bright where many meet). Nodes drag (`pos` entries moved, the top shown ancestor and all inside it; a drag swallows its click); Lay out again resets. Pins live on the canvas (a layer translated/scaled with x,y,z; q.left/top in canvas px; drags and resizes divide by `canvasZ`; header drag snaps to 16 px, Alt free); a component can be pinned many times. A pin zooms by dragging its header zoom button (no wheel; `refits` holds each pin's fit), corners and grip zoomed too; nodes snap to 16 px as pins do. The Graph is kept per page (pathname+hash) in pref `birds-eye.graph`: open, nudged, view, pins (id, place, zoom, window and content size); discarded whole if it names any node gone. Saved at once with its key (switching address saves the old, then clears pageKey before swapping pins, so the effect cannot write them under the wrong key); 50 kept by `at`, oldest dropped. Pins: move snaps to neighbours' edges within 8 screen px else the 16 px grid, resize to neighbours' edges (no grid), Alt free; Alt-drag the header leaves a copy (added on release: pins.set redraws all); scale by the header button (window size fixed then scaled, aspect kept); over a pin Shift+wheel and the middle button act on the canvas via `hands`. Board: a second InfiniteCanvas right of the Graph (ResizeHandle, prefs birds-eye.board / -width / -open); pins carry `where: "board"`, `camOf(q)` gives each its x/y/z, pane and hands; a header drag let go over the other pane moves it there; board pins saved with a shadow HTML copy and their data-src mark, live again when the mark is on screen; pinSize keeps hand sizes across redraws. Signed out frames: an iframe named `sluurp-signed-out` makes the SDK's AuthStore memory-only (no stored sign-in read or written), so Hawkeye shows sign-in screens without touching the tab's session. New pins and dialogs from pins go through `spotFor` (row layout). Alt-drag of a pin header shows a ghost at the start; Alt released turns it into a move. Previews open by the pointer (16 px off, flipped for room), drawn over both panes. The screen menu has Signed out first (frames renamed and reloaded), and the frames reopen on pref `birds-eye.screen`. Board pins keep `from` (address, or "signed-out") under an (i); saved as the preview frame's inner host's shadow HTML (previewOf returns a frame whose first div hosts the shadow root) plus both cssTexts; relinked each second when their screen shows the mark. `pressIn` cancels links (toastLink) and undoes an in-app screen change within 600 ms (history.back + toast); a picture-only pin toasts instead. Previews show while a node is held (not on hover), pin after PIN_AFTER held or at once with Alt- or Shift-click (Alt alone kept from opening Firefox's menu: keydown/keyup preventDefault); a shown preview or a drag swallows the click. A node's flow opens on a double click (a click only targets). Reactive SVG attributes by `style`/`stroke`, not `class`. The header's clock button is a frame meter (`ui/screens/frame-meter.tsx`): use it (or a Firefox profile) before optimising; the user's display is 500 Hz, so the budget is 2 ms a frame.
- Pins: bring to front by z-index only (reordering the `pins` array redraws them all and loses the press's click); resize relays out live (rAF, only on size change); zoom only magnifies (relayout on open when wider than the room); fill = body min-size in zoomed px; the window's background is the preview's ground (a dialog's dim); dialogs centred by the preview (flex), their height their own; previews include the runtime's adopted sheets.
- Middle-drag from a frame: the frame's position read once at the press, then `screenX` followed (Firefox gives a zoomed frame's screenX in the frame's pixels: scaled by its zoom). The frames' dev script and the Playground's post `[clientX, clientY, screenX, screenY]`; `boardHands.press/drag`. `InfiniteCanvas` pans with a transform, not left/top.

## Outbound requests per script
- `webapi::may_fetch`: the Reactor is named after the invocation (`reactor.named`), and each fetch's host is checked against settings `fetch.seen` ({name: [hosts]}, `*.domain` allowed): learned while unlocked; with `fetch.locked` = "1" a new host is refused (Forbidden, logged, kept in `fetch.refused`, last 50). Admin: GET /api/fetch-allow (now with `scripts`), PUT /api/fetch-scripts {seen, locked}; Settings section "Hosts each script may reach". Apps can be locked once they have run their paths. Rules (`fetch.rules`, `webapi::verdict`), AdGuard syntax: `||d^` block d and below, `@@` allow, plain name exact, `*.d`, `/re/`, `$script=a|b` (a trailing * matches a prefix), `$important`; important > allow > block; checked before learned hosts. Set by Settings (GET /api/fetch-check), a migration JSON `{ "outbound": { rules | add | remove, only } }` (`app_migrations::apply_outbound`), or `sluurp outbound list|add|remove|only|check`.

## CMS: drafts and publishing (step 1 of the CMS)
- `src/content.rs`: the collection's rows ARE the published content (no reader changes); working copies in `_drafts` (collection, record, data JSON, author, updated, publish_at UTC). Routes under /api/collections/{c}/: drafts (list), records/{id}/draft (GET working+published+state, PUT {data, publishAt} with id "new" for a new entry, DELETE), records/{id}/publish ({at} schedules). Publishing calls api::create_record/update_record (rules, hooks, files, realtime); the minute scheduler builds a superuser Ctx and does the same, clearing publish_at on failure. First draft turns the collection's history on (versions). Superusers only until editorial roles.
- Content types (step 2): settings `content.collections` and `content.locales`; `make_content` adds _slug/_seo/_locale/_of/_published + unique index (_slug,_locale) + history; saving a draft fills _locale and a unique _slug (from title|name|…, slugify folds accents) among published and drafted; first publish sets _published. GET/PUT /api/content, GET /api/collections/{c}/slug/{slug}?locale=, migration key "content".
- Editor (step 3): `ui/screens/record-sheet.tsx` `openRecord` loads `/api/content` (`contentModel`) and, for content, the working copy (GET draft) into `openSheet(record, prefill, content)`: managed _ fields out of the form into a Publishing section; Save draft (PUT draft, id "new"), Publish / Schedule (POST publish {at}), Discard. `collections.tsx` `DraftsStrip` lists drafts above the records. Live preview waits for the delivery API (preview tokens).
- Delivery (step 4): GET /api/content/{c}?locale=&page=&perPage=&sort=&filter= (published, rules apply, default sort -_published, ETag + 304, `private, no-cache`), GET /api/content/{c}/{slug}?locale= and ?preview=TOKEN (working copy, no-store). Setting `content.previews` {c: "/blog/{slug}"} via PUT /api/content {previews}. POST records/{id}/preview makes a 32-char token (setting `content.preview.<token>`, 7 days) and the URL. Client `sluurp/content` (`client/sluurp-content.ts`): `entries(c, opts)`, `entry(c, slug)` signals; on ?preview it reads the draft and takes `{sluurpPreview:{collection,id,data}}` messages (same origin) — the editor's Preview iframe posts the draft on each change.
- Media (step 5): managed collection `_media` (file, alt, caption, folder; list/view rules "" = public), made by `content::ensure_media` on POST /api/media (superuser); "_media" is in schema::MANAGED_PREFIXES. Admin `ui/screens/media.tsx`: Platform row "media", grid (auto-fill minmax 8.5rem), drop or Upload (createWithFile, alt from file name), sheet to describe/copy address/delete; thumbnails via fileObjectUrl (project-safe). `MediaField({value,onChange})` = Choose dialog (kit Dialog) giving `/api/files/_media/{id}/file`; used for the content sheet's "Picture when shared" (_seo.image). Sites resize with ?w=&h=&fit=.
- Roles (step 6): `content::role(ctx)` reads the caller's `roles` (writer < editor < publisher; superuser = publisher), `need()` + `own()` guard every draft route: writers only their own drafts (author kept when an editor edits), editors any + discard, publishers publish/schedule; publishing runs `as_server(ctx)` (superuser auth, caller's email) past the collection's write rules. `{review:true}` on PUT draft stores `_review` in the draft data → state "review" (stripped on publish). GET /api/content says `role`. `_media` create/update for the three roles, delete editor/publisher. Client `drafts(client, c)` in sluurp/content: role, list, get, save(id, data, {review}), publish, discard, previewLink. The admin stays superuser-only; roles are for apps' own editors.
- Agents (step 7): `content::agent_tools()` + `call_agent(db, name, args)` hooked first in mcp.rs tools/list and tools/call: content_model, list_entries, read_entry (id or slug), list_drafts, list_media (reads, `AGENT_READS`, allowed for read keys via `may`) and save_draft (write keys). Agents write as author `agent` through `store_draft(db, c, id, body, author, only_own=true)` (the shared save path): never people's drafts, never publish; `review: true` hands it to a person.
- Server-rendered content: `content.previews` patterns (`/blog/{slug}`, `/{locale}/blog/{slug}`) are the entries' site addresses. routes.rs layer: a page at such an address gets `content::head_for` tags (canonical, og:*, description, twitter card, og:locale, article:published_time, hreflang from `_of` families) via `with_head` (also replaces <title> with _seo.title or the entry title); `/sitemap.xml` adds `sitemap_urls` (with xhtml:link alternates); `/<dir>/feed.xml` uses `feed_for` when a pattern is `<dir>{slug}`. All read as anonymous. Client: `getEntries`/`getEntry` (await, via Sluurp collection list, server twin too) and `Body` draws plain HTML first (server: `__sluurp_host` in globalThis → plain only).
- Content events: `apply()` emits `content.published` {collection,id,slug,locale,address,by}; save with review emits `content.review`. GET /api/content `review` {c: n} for role holders → amber count in the sidebar badge (shell.tsx reloads the model with recordCounts). MCP save_draft is undoable: undo path `draft:{c}/{id}`, before = the Draft as JSON or None (new → dropped). Never hold ACTIVITY's std Mutex across an await (handler stops being Send).
- Import: `src/content_import.rs` POST /api/content/{c}/import {format markdown|wordpress|strapi, files|text, drafts}; superuser. Markdown → blocks (headings, lists, todo, quote, code fences with lang, divider); WXR read with roxmltree (`allow_dtd: false`, nodes_limit) — never regex for XML, never allow DTDs (billion laughs, XXE); HTML → blocks by element (Rust regex has no backreferences). Published directly with `_published` from the source date via create_record(superuser), else drafts. Admin: Import button on content collections (`ui/screens/content-import.tsx`).
- Translations: GET records/{id}/translations (root = _of or id; published family + drafts with that _of; `missing` locales), POST records/{id}/translate {locale} (working copy minus id/_slug/_published/_review, _of root, `store_draft` "new"). Admin sheet: Languages buttons (openRecord({id})) and "The original (XX)" read-only box; ContentEditor has the same row.
- `sluurp/content-editor` (`client/sluurp-content-editor.tsx`): `ContentEditor({ client, collection })` list ↔ sheet; GET /api/content gives `fields` per content collection to people with a role. Typing writes into the open entry without signals (redrawing would steal focus). Never wrap a BlockEditor in a <label> (spaces and presses go to the label: each space made a new block). An empty body starts as one empty text block, or the first keystrokes are lost. `tsconfig.paths.json` is regenerated by the running dev server from its import map: restart it after adding a client module.
- sluurp-examples/blog: the CMS starter (V1 migration with collections + "content" + records; routes/[locale]/index.tsx, [locale]/[slug].tsx; shell.tsx). Pitfalls found: a top-level `[param]` route matched the server's own `/sluurp-jsx-runtime.js` fetch → infinite render loop (fixed: params never match file names, `routes::is_asset`); literal `import()` in a module a server page imports breaks the IIFE build — name lazy browser-only modules through a variable; QuickJS has no Intl date styles, format dates by hand on the server; Tailwind preflight strips h2/ul in Body → style with `[&_h2]:…` on the wrapper.
- Body in blocks: a content collection's json field named body|content|blocks is edited with Pages' BlockEditor (`ui/screens/blocks-field.tsx`, sluurp/pages fetched on first show; configures pages only if `configured()` is false — new export in host.tsx). Sites draw it with `Body(blocks)` from sluurp/content (lazy, read-only BlockEditor; BlockEditor returns an array of nodes: flatten before replaceChildren). "Publish at" is DatePicker + TimePicker (local time). Release e2e binary embeds client files: rebuild after client edits.

## Layout without breakpoints (rule)
- Plugins (`src/plugin_registry.rs`, `src/plugins.rs`): `sluurp plugin add|remove|update|list|registry|new|release`. Registry = SluurpHQ/plugins (public; plugins under the Sluurp Extension License; local checkout ~/dev/sluurp-plugins) or owner/repo, git URL, folder; index.json {plugins:{name:{description, license, commercial, kind, category, keywords, versions:{x:{sluurp, requires (plugins), deps (packages), main?, files:{path:sha256}, listing (media), changelog, released}}}}}, tags name@version. Installed into the server store (vfs; read as app/plugins/<name>/). No lock file in the app: package.json names them (@sluurp-plugins/* packages; others under "sluurp": {registries, plugins: {"owner/repo:name": range, name: "file:path"}}); the store keeps `_plugins.json` (version, registry, range, explicit, requires, main, files). Resolution = semver, highest allowed; prune orphans. Private: machine git (bare cache in temp, git show tag:path) or SLUURP_PLUGIN_TOKENS/GITHUB_TOKEN (ENC ok); allowlist SLUURP_PLUGIN_REGISTRIES. Plugin code: plugins::call_file runs a module with a QuickJS loader resolving plugin:name[@range][/file] and ./own files only. Exports: extensions+transform, invoiceFormat {name,label,countries,contentType,extension,build}. Billing: GET /api/billing/invoices/{id}/einvoice/{format} (/ubl = peppol); get_invoice gives einvoices[] for the issuer country (country field or IBAN). Types: types/sluurp-global.d.ts (copy in the plugins repo). Keep LICENSE of SluurpHQ/sluurp and releases in step with website/routes/terms.md.
- `Sluurp.XML` (webapi.js + `src/xml.rs`, host op `xml.parse` → `{ n, a, c }` tree; roxmltree `allow_dtd: false`, 10 MB, 1M nodes): `parse` → object (`@attr`, `#text`, repeats as arrays), `stringify(object)`, `document(text)` → XmlNode (find/findAll with name, *, [a], [a=v], " " and ">"; from the root a selector starts above it), `respond(text)` → `{ status, body: { $xml } }` which /api/fn answers as application/xml. /api/fn bodies with an xml or text/* content type arrive as text.
- Environments (`src/config.rs`): `environment()` = --env / SLUURP_ENV / development|production; `resolve(db, env)` layers .env, .env.<env>, .env.local, .env.<env>.local, admin values (setting `config.values.<env>`, envs indexed in `config.envs`), process vars (only for names the app mentions, plus PUBLIC_*). Server code: `ctx.env.NAME` (host op "env", `ENVIRONMENT` is the name). Browser: PUBLIC_ only via import.meta.env (env.rs, same files). Secrets: `ENC(v1:<kid>:<b64 nonce|ct>)` AES-256-GCM, kid = sha256(key)[..4] hex; key = sha256(SLUURP_MASTER_KEY) else <data>/master.key; SLUURP_MASTER_KEY_OLD for rotation. CLI `sluurp env encrypt FILES | enc V | dec V | rotate FILES`. Admin screen `ui/screens/environment.tsx` (Platform "environment"): checks against .env.example (comments with required/secret), masked values (`••••••••last4`), sources and overrides.
- Browser connections (`src/connections.rs`): Connection-Allowlist header (Chrome 152+) on app HTML pages from a per-server policy (setting connections.policy, cached in a static, loaded at start in main.rs): report (default, Connection-Allowlist-Report-Only + Reporting-Endpoints to POST /api/reports/connections, refused origins counted in connections.seen, capped 200) / enforce / off; response-origin always; /_/design-frame always `(response-origin)`. GET/PUT /api/admin/connections; migration key "connections"; Settings section `ui/screens/connections.tsx`. Patterns validated (no quotes, parens, spaces) before going into the header.
- Interface rules: see the designer-eye skill (~/.claude/skills/designer-eye). Done in the kit: `hover:` wrapped in @media (hover: hover) by the Tailwind engine (also -hover and [:hover] variants; hand-written CSS hovers wrapped too); never `transition-all` (name properties); Button `active:scale-[0.97]`; `switchTheme()` from sluurp/theme holds transitions while switching; `menuPanelClass(name, extra, { instant })` (context menu opens without animation); Image/Avatar 8% hairline outline; sidebar layout skip link (main has id="main" tabindex=-1). Don't use sr-only + focus:not-sr-only for skip links (position fights); slide an off-screen fixed link in on focus.
- Grid position vars (Temani Afif): children get --sluurp-cols = round(down,(100cqw+gap)/(cell+gap)), --sluurp-col/-row from sibling-index(), --sluurp-rows from sibling-count(); `divided` draws gap lines with ::before/::after whose opacity/insets use min(1, …). Register such vars with @property (<integer>/<length>) or descendants re-evaluate sibling-index()/cqw in their own context; a <style> inside a grid counts as a sibling. Fallback when sibling-index or length/length division is missing: offsetLeft/offsetTop measured, set inline.
- Content-driven switches: `Fit({ short })` (row while it fits, else `short`) and `Decor({ avoid: "--name", min })` (fades before touching the element with that anchor-name) in client/kit/flow.tsx. Technique (Ahmad Shadeed): an overflowing scroll container's scroll-timeline is active → a 1ms animation on it sets `--sluurp-over:1` → `@container style(--sluurp-over:1)`; Decor measures the gap with anchor positioning plus a `min`-wide ::after. Pitfalls: put the animation inside `@supports (animation-timeline: --a)` (else it runs on time and sticks at 1); rules inside @container add no specificity, repeat the full selectors; reset the var on each piece so nested ones don't inherit. Fallback without support: ResizeObserver sets `data-over`, with the same rules.
- Lay out from the room, not the screen: kit Flow (`client/kit/flow.tsx`: Stack, Cluster, Grid min=, Switcher threshold=, WithSidebar, Center, Reel; each a container filling its width, fluid gaps via cqi) for new layout; container variants (`@3xl:`, `@[40rem]:`) where a component must rearrange; never `sm:/md:/lg:` in app screens (only the app frame and preferences). MikroSchool: `body, #page { container-type: inline-size }` (theme.css), all app breakpoints converted to the same-width container variant (sm→@[40rem], md→@3xl, lg→@5xl, xl→@7xl); app/admin untouched (it draws in the admin).
- Pitfalls: a container takes no width from content (give it one, or it shrinks to nothing in a centring parent); a container is the containing block for position:fixed inside it (portal overlays to body, as the kit does); type in rem + vw clamp, not cqi (zoom must still enlarge it).
- Kit Navbar/SidebarLayout/GridList are breakpoint-free: Navbar folds its links when they don't fit (measured), SidebarLayout slides the sidebar away below 56rem of room, GridList auto-fills 17rem columns.
- Base styles: touch-action: manipulation on buttons, links and fields (no double-tap zoom; pinch kept).

## Queues and workflows (src/tasks.rs, src/workflows.rs)
- Work for later: `ctx.queue("emails").add(payload, { delay: "10m", at, priority, key, attempts })` from any server code; handler `queues/<name>.js` (`export const concurrency`, `attempts`, `anywhere`; default export gets `ctx.body = { id, queue, payload, attempt, key }`, its return is the result). Kept in managed `_tasks` (status pending/running/succeeded/dead/cancelled). Claim = one `UPDATE … WHERE id = (SELECT … LIMIT 1) RETURNING`; lease 30 s, heartbeat 10 s, reaper every 10 s; backoff 2^n s ≤ 60 s; `key` dedups per queue (unique index queue+key); succeeded kept 7 days. Admin: GET /api/admin/tasks, POST …/{id}/retry|cancel.
- Durable runs: `workflows/<name>.js` with `ctx.step(name, fn)`, `ctx.sleep(name, "1d")`, `ctx.waitFor(name, event, { match, timeout })`; start `ctx.workflow(name).start(input, { key })`. Runs in managed `_workflow_runs` (steps JSON); resumed as tasks of queue `workflow:<name>`, replayed from the top with saved steps (side effects only inside steps). A park is the error `__sluurp_park__`. `ctx.emit` delivers to waiting runs (`workflows::deliver`).
- Swarm: tasks/runs replicate (their tables are in the project's file, so their pages do). Leader runs everything; `export const anywhere = true` handlers also run on followers, which claim/beat/finish via `/swarm/tasks/{op}` on the leader (mTLS) and must not write records. e2e/tests/swarm-tasks.spec.js.
- `crons::app_scripts(state, "jobs/" | "queues/" | "workflows/")` finds an app's scripts in bundles and served dirs.

## MCP (coding agents)
- Building an app over MCP: `describe` first (collections with fields and rules, files by kind, modules, in a few lines), `create_collection` / `update_collection` (server-side, checked as the admin checks), `write_file` / `edit_file` for routes and islands, then `check_page {path}` (the page at 390 and 1280, in words: errors, too wide, headings, buttons, designer-eye's findings) instead of screenshots. Then `measure_page {path, widths?, selector?, depth?, scheme?}`: the page as numbers at 390/768/1280 (each part's box, padding, flex/grid and gaps, the typeface actually drawn, size/line height, colour on its background) and its clashes (text over text, control over control, spills out of the parent or past the screen, cut text, tap targets <24px, text <12px, weak contrast measured on the real background). Fast (about 2 s) and exact: find and check layout with it; `look_at_page` (same arguments, plus `whole`) for how it looks, as JPEG slices short enough to read, once fonts and images have loaded. Both run in a headless browser of their own (`src/page_shots.rs`, `src/page_measure.js`), no admin needed. Islands and `Styled` wrap in `display: contents`: the measure walks through them. Designing a site or page: `design_guide` first (src/design_guide.md: photos, typefaces per place, contrast, rhythm, flourishes, critique, mistakes caught); add each new design lesson to that file. Records: `admin_api` (GET/POST /collections/{name}/records). The page tools need the headless admin: a broken admin module (e.g. a duplicated declaration in ui/stories.tsx) leaves them all missing.
- `src/mcp.rs`: POST /mcp, JSON-RPC (initialize, tools/list|call, prompts/list|get), key in default project's setting `mcp.key` (SHA-256), made at POST /api/admin/mcp/key. Own tools: describe, list_files, create_collection, update_collection, list_components, read_file, write_file, edit_file (both compile-checked, dev only), search_file, check_compile, data_model. Others relayed to the signed-in admin over `/_/mcp-bridge` (NDJSON stream; answers POSTed to /_/mcp-bridge/answer/{id}; a `{"image":"data:…"}` answer becomes MCP image content).
- Admin side: `ui/kit-agent.tsx` `startBridge` (at sign-in, via `ui/admin-agent-tools.ts`) and `offerTools(key, tools)` per screen (UI Kit: its agent's tools + screenshot; Hawkeye: screens, frames + hands). Hands in `ui/kit-agent-hands.ts`: press/hover/type/key/drag/scroll/inspect/zoom/screenshot, wait up to 4 s for an element; `frame: "admin"` is the admin page; `useFrames` switches to Hawkeye's frames.
- OAuth (`src/mcp_oauth.rs`): /.well-known/oauth-protected-resource and oauth-authorization-server, /oauth/register (DCR, redirects localhost or https), /oauth/authorize (a page reading the admin's `sluurp.admin.auth.default` token; POST /api/admin/mcp/authorize gives a code), /oauth/token (PKCE S256, once) → `mcp::issue_key`. 401 from /mcp carries WWW-Authenticate resource_metadata. Keys: setting `mcp.keys` [{digest,name,scope read|write,project}]; read keys see only `READS`.
- Activity: every tools/call recorded (200 kept), GET /api/admin/mcp/activity, POST /api/admin/mcp/undo/{n} restores a written file (or removes a new one). Writes under /components run the UI Kit's run_tests when open and append the result. Hands flash an amber outline; a pill names the tool (`working` in kit-agent.tsx).
- Headless admin (`src/mcp_browser.rs`): with no bridge, tools/list and live tool calls run `ensure_admin`: the installed Chrome/Edge/Chromium (or SLUURP_BROWSER) started `--headless=new` on `/_/agent-login?code=` (one-time, 60 s: puts the first superuser's session in localStorage, opens #/components), waited for up to 25 s; closed after 10 min idle; its pid kept in the profile dir so a later start sweeps browsers a dead Sluurp left.
- Admin agent (`ui/admin-agent.tsx`): AgentButton in every Header; /api/ai/step loop with `toolsNow()`; mounted in body inside `div.contents[data-admin-agent]` (the admin styles `aside` with left:0; its fixed classes requested with useClasses).
- Data grants: `webapi::may_use` per collection op (read/write), setting `data.seen`, same Only these switch and refused list; migrations exempt.
- Fixed after dogfooding: a story's own component now wins over a kit one of that name (withHelpers importedOwn), and a story's own signal import is no longer doubled (components.tsx `bare`).

## Views: an app composed as SwiftUI composes one (`sluurp/kit/views.js`)
- `<App><SplitView><Sidebar><Link to="pupils" /></Sidebar><List search sort="name" /><Detail /></SplitView></App>` is a whole app: lists, details and forms from the schema (`GET /api/collections/{name}/fields`, the caller's fields with read/write allow|conditional|deny).
- SplitView: 3 panes while they fit, 2 with the sidebar behind a button, 1 at a time with a way back; `prefer={{ sidebar: "right", listWidth }}`. Parts find their split view and form by the page (`[data-split]`, `[data-form]`), so they work however they are built.
- List: `title`, `filter` (a function of a row; follows the signals it reads), `searchIn`, `searchLabel`, `tools` (beside the search), `empty`, `href` (rows lead to a page), `columns`, `prefer: "table"|"rows"`, children `(row) => <Row leading title subtitle trailing />`; skeleton rows while loading; "n / m" when narrowed.
- Detail: `{(r) => <Form of={r}><Section title><Field name="x" /></Section></Form>}`; default: every readable field. Fields save as typed (400 ms), read-only where `write` is deny, relations as a choice of the related records. New = a draft created at once with only what was filled in; Delete asked first (AlertDialog).
- "Show the code" (dev, where elements carry data-src): `/_/design-edit` op `replace` writes the default out as the code it stands for, importing what it needs.

## Auto layout and styles
- `Page`/`Block` (`sluurp/kit/auto-layout.js`): role main|aside|media, min, ideal, priority, fold; `Grid` children take `span`/`rows` (bento). The kit has no `sm:/md:/lg:` left: clamp + cqi, container variants, dialogs/sidebar become sheets by their own width, `pointer-fine:` for text size and hover-only controls.
- Styles (`sluurp/kit/styles.js`): a point on eight axes (room, voice, character, geometry, depth, contrast, warmth, energy) → `styleOf(axes, { brand })`; `POINTS`/`PRESETS` (12 named), `INDUSTRIES` (regions, brands, recipe, `must`), `seeded(seed, industry)`, `paletteFromLink(coolorsUrl)`. `<Styled value={style}>` applies it (headings, sections, radius, borders, shadows; not inside `[data-pane]`). Recipes: `<Template recipe="saas|launch|agency|school" style={…} />`. Studio: Storyboard → Layout → Templates (StyleRadar).
- Motion props on any element (no import, no `motion.div`, no AnimatePresence): `initial`, `animate`, `exit` (played before `<Show>`/`<For>` remove it), `transition` (`duration`, `delay`, `ease: "quintOut"`, `type: "spring"`), `whileHover`, `whileTap`, `whileInView` + `viewport={{ once }}`, `variants` (props become names; children with `variants` follow, `staggerChildren`), `layout` (FLIP on any page change; HTML only). `pathLength` draws SVG lines. Signals are read by calling (`n()`), written with `.set`/`.update`; there is no `.value`.
- Editors: in development each served app gets `.sluurp/` (types, client sources, a tsconfig with every sluurp/ path; git-ignored) and a `tsconfig.json` extending it (`src/app_types.rs`).

## UI Kit: trying a source edit
- Source's flask (`tryOut` in `ui/screens/components.tsx`): the draft compiled by `/_/playground.js` into a blob, put in the Playground frames' import map at the file's served URL (`/kit/x.js`); only `Frame` reads it (Playground, never Docs or the site). Shared across admin windows by the `sluurp-try-out` BroadcastChannel (one per window, closed on hot reload). `classesChanged` spots an edit inside a class string: `sluurpSwap` replaces the words on the page in place (useClasses for the new ones), the draft compiled quietly (no reload); code edits go as `sluurpModule` (the compiled draft): the frame's `withDraft` walks the story's imports (texts cached; Sluurp's libraries and /_/ skipped; resolved with import.meta.resolve against document.baseURI, as a srcdoc's origin is "null"), remakes as blobs only the modules leading to the changed one, and draws again; `sluurpModuleFailed` falls back to a reload (`tryFrames`). A class swap arriving before the frame has drawn waits; one already worn is no miss. A frame written again is covered by a still copy until it posts `sluurpDrawn`.

## Admin: Preferences, watches, live charts
- Preferences (`ui/screens/preferences.tsx`, from the account menu): sidebar groups (`group:<id>`) and screens hidden (`sidebar-items.ts`, pref `admin.sidebar-hidden`), groups folded (`admin.sidebar-folded`; kit `SidebarGroup` `folded`/`onFold`/`foldable`), and devices (`kit.devices`; `DEVICES` in `ui/kit/frames.tsx` is kept from it, never empty). Admin prefs are per account on the server: a test tab signed in as the same admin changes the person's screen.
- System: live charts (`ui/screens/live-chart.ts`, canvas, six hours a point a minute, the minute under way from per-second counts) from `GET /api/admin/live?since=&minutes=`; watches (`src/watch.rs`, `/api/admin/watches`): above a line or unusual (3 sd over the hour before), an `alert` event and a mail, once until ordinary.

## Sites: design on the real code
In dev (hot reload on), every JSX element of the app's .tsx gets `data-src="file@offset"`, and every top-level Markdown block does too. The admin's Sites screen edits the files through `/_/design-edit`: class, attr (text or `code: true`), text, insert (with `import`), remove, move, duplicate, wrap, unwrap. It reads through `/_/design-source` and writes through PUT. `/_/design-frame?file=&story=&props=` shows one component on its own; props may be `{"$collection": name, limit}` or `{"$json": url}`. Sluurp's own modules are never marked (`prepare_library`). Use `Records` (`sluurp/kit/records.js`) to list a collection: it's async, and the browser runtime now waits for async components too. Pitfalls:
- a component's `data-src` goes on the element it returns, which is its usage site;
- keep `class` a plain string when an element should be styled from the canvas;
- a page drawn on the server runs no handlers, so wire them in islands.

## Motion: `sluurp/kit/tween.js`
GSAP-like `timeline().to/from/fromTo/set/call/label`, `stagger`, `at` ("<", "+=0.2", labels), GSAP ease names. It can tween x/y/scale/rotate, any CSS property or --var, colours, `text` (typed) and `draw` (SVG lines). Use `onView(el, tl)` or `scrub(el, tl)`. Frames are pure functions of time, so plays can `tl.seek(t)` or `tl.progress(p)` and then assert. Transforms and opacity play on the compositor (each round sampled into Web Animations keyframes), except on `preserve-3d` elements (the compositor's opacity flattens them); while paused, values are also written inline, so tests read `style.transform`. `animate(el, to, { type: "spring" })` keeps the speed of the animation it takes over. `TimelineView` is the Jitter-like track view. Scenes: IsoStack, TerminalReplay, FanOut, IsoGrid, BuildUp (`[data-build]` blocks, `[data-words]`). Pitfalls: scenes stay still on the server (`__sluurp_server`); don't use GSAP itself (its licence bars products that compete with Webflow, and Sluurp has a site builder).

## The UI kit's tools: tests, design, agent

On the Test tab, **Run** runs the shown component's plays (off when it has none) and **Run suite** runs every story's play (kit and app), timed, All or only Failed; a result opens its story (`ui/kit-suite.ts`; e2e: "every story's play passes"). Plays can guard layout: compare rounded `getBoundingClientRect()` edges with `toBe` (sluurp/test has no toBeLessThan). The Playground runs a story's code apart from its file, but carries along what it uses from the file (top-level helpers, constants, their imports, wherever they sit); story args must be literals (a named constant in `args` comes through empty). Controls: ≤3 choices are a segmented `ToggleGroup variant="segmented"`; text with line breaks, or `argTypes: { x: { control: { type: "code", language: "tsx" } } }`, is an editable `CodeView`; `children` shows only when the story sets it. A story's control can follow the component: `dispatchEvent(new CustomEvent("sluurp:prop", { detail: { prop, value } }))`. Phone/tablet previews sit on `InfiniteCanvas` (middle/Space drag, wheel scroll, Ctrl/Shift wheel zoom). Preview frames must not each open an EventSource: a board of them uses up the browser's 6 connections per server and nothing else loads. The Playground's **Design** tab runs designer-eye in every frame (a score a size in Multi, must/should/could on its element, Try fixes/Undo; `ui/design-review.tsx`). **Export** (on Source) makes a web component zip: one module with the runtime, the kit components used, the CSS of every class they can show and the font, in a shadow root (`/_/kit-export`). The **Agent** (sparkle in the header, or the AskField over the preview) makes and changes components with tools run in the page: list/read/write files (new ones in the app's `/components/`, edits shown in Source, which is editable: Edit, Save → `/_/component-write`, dev only), kit_props, get/set the Playground's code and props, frames (add, remove, move, resize, theme, network, debug), run_tests, review_design. Its model turn is `POST /api/ai/step` (the browser runs the tools; the conversation goes back and forth in the provider's shape). Its guide is `ui/kit-agent-guide.ts`: keep it current with the kit's rules. Stories can have Storybook `decorators` (a stage drawn round the story in previews and frames, not in its code or export).

## Search by meaning

`list({ near: "words", on?: "title,body" })` / `?near=` returns rows closest first with `_score`, under rules and `filter` (src/semantic.rs). Zero config: vectors made lazily per row, kept in `_vectors_<dim>` with a text hash, so edits re-embed. Embeddings come from AI settings `embed_model` (OpenAI-compatible `/embeddings`); without one, a hashed words+trigrams vector (lexical only). sqlite-vector is compiled in (build.rs, native/sqlite-vector, MSVC shims for strcasecmp/popcount/cpuid) and set up only on the connection that searches, via `Storage::vector_steps` — never auto-registered, as its init creates `_sqliteai_vector` in the database.

## Row types from an inline schema

`export const schema = {…} as const` in a route; in an island `import type { schema } from "../routes/x.tsx"` and `type Todo = RowOf<typeof schema.todos>` (`RowOf` from `sluurp/sync`): required fields typed, others `| null`, bool always boolean. Never repeat the fields in a hand-written type.

## Two-way binding

Kit fields bind a signal both ways: `<Input value={title} />` — never add `onInput={(e) => title.set(e.target.value)}` (React's way). Same for Textarea, Switch/Checkbox `checked`, Select, Combobox, Slider, DatePicker, TimePicker. A plain value or a function (`value={() => x()}`) is read-only: pass the signal itself. Native `<input>` does not bind; prefer the kit's. Keep examples as short as they can be for the same result.

## Pickers

Never `<input type="time">` or `type="date"`: the kit has `TimePicker({ value: signal("HH:MM"), step })` (hour, minute and AM/PM columns in a Popover; a Signal value is set in place) and `DatePicker({ mode: "range" })`, which shows two months side by side from 640px (`Calendar numberOfMonths`; spill-over days are blank beside another month).

## Live tables and chart data

A page's `live: [collection]` (editors toggle it in the table toolbar) reads that table through a sync shape (`rows.ts` `liveShape`); others read once on open. Charts read once per page through `rows.ts` (`readOnce`, on `globalThis` so hot reloads keep it); a chart with `live` uses a sync shape and redraws via `version()`; `filter` slices its first source. Sync `keep` stores in IndexedDB (`sluurp-sync` db), only shapes of ≤ `KEEP_AT_MOST` (2000) rows, keyed per person; `logout()` deletes the db. A missing module or asset is a 404 (`missing_files`), not index.html.

Columns: `columns[collection][field] = {title, icon, pay, required}` — `title` is the words shown, `required` stars it for joiners and lists it under "Still to answer"; a yes/no question is a `select` with values [Yes, No]. A `file` column shows its picture (`pictureOf`, fetched with the sign-in) and a `gallery` view (needs a file column) shows rows as pictures; "Add pictures" creates a row per file, three uploads at a time. A table's `load()` must not track `page()`: a redraw re-reading rows raced with rows just added.

## Folders of pages: sections without a screen

A page with `kind: "folder"` lists the pages whose `parent` it is, a row each by its `props` (`{name, title, type: text|number|date|bool|select|person|formula, values?, formula?}`); each page fills in `values`. A `formula` is chart-language arithmetic over the page's values plus `rows` (its first table's row count): `places - rows`. `template: "page:<id>"` (or an app template id) is what the folder's New makes, with `parent` set. `nav: true` (maker/superuser only) shows it as a section in the app's navigation; MikroSchool puts nav folders at the `folders` slot of `NAV`. Icons may be `svg:<svg…>`, drawn through `cleanSvg` (allowlisted shapes and paint; xmlns added). UI: `client/pages/folder.tsx` (`FolderView`, `PropsPanel`). Prefer a folder of pages over a new sidebar screen when a section is "a list of things, each with a table". Sign-ups: a page's `join: {rule, limit (number|value name), open (value name), self: {field, via: "coll.childField.ownerField"}}` lets non-editors add their own row to the first table (server: `pages::before_row` fills `by`, checks open/self/limit under a `<collection>#join` lock; rules gain `(rule) && by = @request.auth.id` for create/delete); `shown` adds `may.join` and `join_for` (who they may sign up). Joiners may also update their own row (not `by` or the self field: `before_row_update` strips them). Formulas see `rows`, `<field>.<value>` counts (value slugged, lower case) and `<field>.sum`. Action blocks `{type:"action", action}` run the app's `configurePages({ actions: () => ({ name: { label(page), run(page), may?, confirm?, variant? } }) })` — MikroSchool's are in `app/page-actions.ts` (tell, charge). Server code reads pages with `ctx.pages()` (id, name, parent, kind, values, collection, tables, nav; read only). `join.label` names the button. `join.claim: true`: editors make the rows (times, with `by` empty); a joiner PATCHes `by` to themselves (under the `#join` lock, `open` checked, at most `limit` or 1 each) or to null; no joiner create/delete; answers only on a row they hold (`before_row_update` takes the record id). Families don't see `by`; editors do. `isPerson` counts `_users` relations too. MikroSchool template `school:times`. Seeded pages also take `columns` (titles by collection and field). Dropping a field drops the indexes that name it first. Seeded pages take `"merge": true` to update an existing page's kind/props/values/template/nav/join/look — how a later migration changes pages an earlier one made.

## Migrations: `migrations/`

`V<ver>__<words>.{json,sql,js,ts}` run once each in version order at `serve` start (and `sluurp migrate [--plan]`), recorded in `_app_migrations` with a checksum; a changed ran file stops everything after it; `R__` reruns on change. A run is all or nothing: `run(..., snapshot)` snapshots the db (`snapshots/<when>-migration/default.db`, via `backups::new_dir`) before the first due file, and on any failure `Storage::restore` copies it back in place (SQLite backup API, one step, pool stays open). Only `.sql` is one transaction by itself; `.json` and `.js` commit as they go, which is why the snapshot exists. `.json` = import doc (collections, then records in relation order) and/or `{ "patch": … }` (RFC 7386 merge over `{collection: {fields: {…}}}`, `null` drops). `.js` gets the job `ctx` and may return a document to import (records, settings, conversations, pages, feeds, and `posts`: `{id, feed, author, body, reply_to?, created?, likes?, pinned?}`, written through `social_create`/`social_like`/`social_pin`) (use that for bulk data: the sandbox has 5 s). Beside the app = shared (run once for app + reports). No sample-data flag: an install without sample data leaves that file out. See `src/app_migrations.rs`.
In a `.json` (or a document a `.js` returns), `"id": "$id_<name>"` lets the server make the id, and `"$id_<name>"` anywhere else (a relation, a list in a JSON field) becomes it: forward references and cycles work; an unknown placeholder fails the migration naming it. Done in `api::apply_import`, so imports and seeds have it too.

## Hot reload of Sluurp's own client

A debug build run from its repo (`watch_library` non-empty) does not pre-bundle libraries (`src/lib.rs` `editing_library`), so edits to `client/` swap in place; a bundled module cannot be swapped, and its stale bundle hid edits.

## Admin names

The component workshop screen is the **Storyboard** (#/storyboard, view id `components`); Birds Eye is **Hawkeye** (#/hawkeye, view id `birds-eye`, file ui/screens/birds-eye.tsx). The kit library itself is still "the kit"/"UI Kit". Admin interface font: Inter via `--sans`; never Tailwind `font-sans` (use `font-[family-name:var(--sans)]`).

## Pixel-exact at 125%

Windows at 125% makes 1px = 1.25 screen px: a 1px line drawn as a box (`h-px bg-border`) smears over two rows and reads as doubled, and 2px padding (2.5 px) centres unevenly. Draw hairlines as borders (`border-t border-border`) and insets as transparent borders (`border-2 border-transparent`): borders snap to whole screen pixels. The infinite canvas places on whole device pixels (`onPixel`).

## Swarm: one writer

In a swarm only the Raft leader writes. Other nodes forward any request that may write to it (everything but GET, HEAD and OPTIONS, and a GET with `?near=`, which makes vectors) through `swarm::forward_writes`, and their project databases refuse any commit that didn't come from the log, so crons, jobs and server code that write must run on the leader (`swarm::runs_here`). A transaction's pages are one Raft entry (an LTX file read back from the leader's WAL), applied on every node in one transaction through `sqlite_dbpage`, so every node holds the same file page for page; the write is answered once a majority has the entry, and a node whose file is not where an entry starts takes a whole copy from the leader. Nothing is evaluated twice, so `CURRENT_TIMESTAMP` defaults, triggers, `random()` and extensions included are the leader's answer on every node: no clock pinning, no SQL rewriting. Do not add a path that runs SQL on a node other than the leader to "replicate" it (only the leader's pages travel). A joining node copies every project first. `_node/<project>.db` (attached as `_node`) is each node's own: logs, metrics, presence, OAuth states, dev plugin files. Not replicated: `_system` (apps, deploys) and `--attach` databases. Each node says its version, SQLite and apps' data models at start (`node:<id>`); a learner is promoted to voter only when its SQLite is at least the leader's, and a node with an older one refuses to start. Tests: `e2e/tests/swarm-data.spec.js`, `swarm-clock.spec.js` (determinism), `swarm-own-data.spec.js`. `sluurp restore` refuses to restore a single swarm node.

## Serving: --port and --host

`sluurp serve --port 3000` or `--host 0.0.0.0` sets one half of the listen address and keeps the other half; `--addr host:port` sets both.

## Pages: topics, formatting, pictures, tables

`#word` (with a letter) is a topic: drawn as a tag, offered by `#` in the editor (`Links.tags`/`Links.tag`), listed at `#/pages/topic:<name>`, `GET /api/pages/tags` and `/api/pages/tags/{tag}`. Selected words get formatting buttons. A figure's `width` (15–100, a share of the column) is set from its corner handle. A simple table shows a + on the line between columns or rows. Inline `$math$` in an article is drawn as one unbreakable piece, as wide as Temml draws it.

## Stylesheets in components: no unstyled flash

A `<link rel="stylesheet" href="…" precedence="…">` rendered in a component is a resource, put in the document's `<head>` once, in order of `precedence`. While one has not loaded, the update that renders it waits and the old UI stays on screen. This applies to a transition, to a default update (setState from an effect, timer or promise, or `root.render`), and to a document's first render. A sync update inside `<Suspense>` shows the fallback instead. A click or `flushSync` does not wait, as in React. Prefer `precedence` links over plain ones for CSS that belongs to a component: plain links get none of this.

## Folder plugins and what they require

A plugin the app ships as a folder (`"sluurp": { "plugins": { "store": "file:../plugins-pro/store" } }`) is taken in again when its files change. Its `deps` are then resolved only when missing or installed older than the range (a raised `storefront: ^0.2.3` over 0.1.3 upgrades it). The app's own folder plugins and versions newer than a range are its choice and are never replaced or downgraded.

## Client addresses behind proxies

`security::client_ip` believes `X-Forwarded-For` only from trusted hops (loopback, private ranges, 100.64/10, Cloudflare's edge). Through Cloudflare, the client is `CF-Connecting-IP`. Bun's front must pass those headers on everywhere, WebSockets included (`/api/sync` was once logged from Cloudflare's edge). A site behind Cloudflare may get Cloudflare's Web Analytics beacon injected; browsers with tracking protection block it ("CORS request did not succeed"): that is not a Sluurp CORS problem.

## The admin when a load fails

A screen's code (`later`, `admin/load.ts` `loadAfresh`) or the extensions' first load that fails (a restart, a deploy replacing the files) waits for `/api/health` and loads the admin afresh, at most once a minute (`sessionStorage["sluurp.admin.reloaded"]`).
