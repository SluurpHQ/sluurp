# Features as plugins

Sluurp's engine stays in Rust: storage, migrations, rules, auth, sync and swarm, HTTP, search, queues and
workflows, Tailwind. Product features (Forms, Pages, Feeds, Billing, the CMS, mail templates) move to
TypeScript plugins in one repository, SluurpHQ/plugins (a folder each), pulled with `sluurp plugin add <name>`
and built only on the public server SDK. What a feature needs that the SDK lacks is added to the SDK, for
every app.

Forms, Pages (with blocks) and the CMS are done. Feeds and conversations stay in Rust for now: see Measured.

## A plugin's folder

`plugins/<name>/` in an app, laid out as an app is; no manifest beyond the registry's `index.json`:

- `functions/<fn>.ts` — endpoints at `/api/fn/<name>/<fn>`, and `/api/fn/<name>/<fn>/<rest>` for a router;
- `migrations/` — run at start before the app's own, recorded as `plugin:<name>`; its collections, named
  `_<name>` or `_<name>_…`, are managed (as Sluurp's own are);
- `admin/` — admin extensions: a screen (`#/ext-<name>`), record cards, actions;
- `tests/*.test.ts` — run by `sluurp test` in the plugin's folder, in a throw-away app with only the plugin,
  a superuser (`admin`) and the people the tests sign in as (`person()`, `person("lisa")`).

## Server code answers as Express does

In `functions/`, a plugin's `functions/`, and `routes/*.ts`:

```ts
export function GET(ctx) { … }                 // one handler per method
export default router()                          // or paths and methods, :params in ctx.params
  .get("/", list)
  .post("/:name", guard, answer);                // a guard returns nothing to let the call through
```

A path served with another method answers 405, none 404. `routes/*.ts` that answer methods are API routes
(their `[segments]` in `ctx.params`); `.tsx` routes stay pages.

## What the SDK gained

- `ctx.request.ip`; `ctx.rule(rule)` (the caller, even in a function run as the system);
  `ctx.limit(key, count, seconds)`;
- `ctx.collections.get(name)` and, run as the system, `ctx.collections.create(definition)`;
- writes from server code publish realtime events, as REST writes do (they already did).

## Pages, in stages

Pages is 6,300 lines of Rust (`src/pages.rs`, 18 route groups), 19,700 lines of client (`client/pages/`,
already TypeScript), and core code calls it (crons: digests; payments: settling a page table's row; pins:
who may pin a page; `ctx.pages()`). MikroSchool and the wiki example build on it. Each stage leaves
everything working and its tests passing.

1. **Storage as collections.** Pages and their pictures move from Sluurp's own tables (`__pages`,
   `__page_images`) into managed collections, `_pages` and `_pages_images`, so plugin code reaches them through
   `ctx.collection`. The Rust code reads and writes them there until it is replaced.
2. **The plugin's skeleton, and the client.** `plugins/pages/` with its migrations; `client/pages/` moves into
   it as `client/`, and `sluurp/pages` stays the import (the import map points at the installed plugin).
3. **Endpoints, group by group,** each from Rust to the plugin's routers with its tests: reading (list,
   search, graph, tags, backlinks, chapters) → writing (create, update, delete, rules) → tables → publishing
   and versions → notes → images, covers, sharing → AI (propose, assist, agent, ask) → the board.
4. **Core's calls become events or hooks:** payments says `payment.paid` and the plugin settles its row; pins
   asks the plugin which kinds it may pin; digests are the plugin's job; `ctx.pages()` goes.
5. **Tests move:** `tests/it/pages.rs` and `page_mail.rs`, and the browser tests of folders and sign-ups,
   become the plugin's, run by `sluurp test`.
6. **`src/pages.rs` goes.**

Done: 1, 2, and of 3 reading, writing, tables, publishing (its mail queued: the plugin's `queues/mail.ts`), versions, paying for a row (a payment for a plugin is settled in its `queues/paid.ts`), notes, mail preferences and the day's letter (its `jobs/digests.ts`) (`POST /api/pages`, `PATCH` and `DELETE /api/pages/{id}` are the
plugin's; it writes only the rows of the pages it changed). Writing brought `HttpError`, `ctx.collections.update`
and `delete`, `ctx.ruleError`, `ctx.documents` (versions), `ctx.now()` and `ctx.newId()`. Old versions kept in
settings move into the change log once at start. Until covers are the plugin's, `ctx.__pageCoverDelete` removes
an uploaded one.

Pages needed, and the SDK now has: record hooks, live rooms, pins, files (`ctx.blobs`), an agent turn
(`ctx.ai.step`), answers streamed line by line (`ctx.write`), an app's own file called (`ctx.app.call`). See
`src/plugin_calls.rs` for what core asks of plugins by convention.

## Measured: feeds as collections (2026-10-03)

100k posts in 20 feeds by 2,000 people, a reader following 500, release build. A plugin call costs nothing
measurable over a REST call; QuickJS is not the problem. The shape of the query is: "the newest 20 across
several feeds (or followed people)" as a collection list (`feed = a || feed = b …`, sorted by `created_at`)
takes 45 ms (2 feeds) to 400 ms (20 feeds), and 55 ms for the followed. SQLite searches each feed's index
range and sorts every match. With statistics (`PRAGMA optimize`) it scans a `created_at` index newest-first
for 20 feeds (0 ms) but still sorts for 2-10, and the followed got slower (90 ms). Social's own SQL avoids
this.

Fixed in the list itself (`storage/sqlite.rs` `merged`): a filter of one field's values (`feed = a || feed = b`,
`feed in (…)`, with anything ANDed), sorted by one field (unsorted is `-created_at`), where an index leads with the
two, reads each value's first rows from that index and merges them in one `UNION ALL`; where matches are many (a
count, stopped at `rows / values`, says so) and the sort field has an index of its own, that index is walked from
its first row instead. Now: 2-20 feeds 0-2 ms, the followed 4-5 ms (raw SQLite's best plan, 0.2 ms). Feeds can be
a plugin; the rest of the gap is compiling a 500-term filter. `skipTotal` (no count of all matches) stays.

## Left

- `sluurp migrate` (the command) runs plugins' migrations too; today only the server's start does.
- Release Forms to the registry (`index.json`, tag `forms@1.0.0`).
- Billing and payments next.
- Feeds and conversations as plugins, now that lists merge per-group ranges (see Measured).
