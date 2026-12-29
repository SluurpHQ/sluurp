# Sluurp

An open source backend in one binary: collections, an auto-generated REST API,
and an admin UI over an embedded database. Written in Rust.

```bash
curl -fsSL https://raw.githubusercontent.com/SluurpHQ/releases/main/install.sh | sh
# Windows: irm https://raw.githubusercontent.com/SluurpHQ/releases/main/install.ps1 | iex

sluurp superuser you@example.com a-long-password
sluurp serve --public ./my-frontend
# App     http://127.0.0.1:8090/          (when --public is given)
# API     http://127.0.0.1:8090/api/
# Admin   http://127.0.0.1:8090/_/
# Client  http://127.0.0.1:8090/sluurp.js
```

Repositories checked out beside this one:

- `../sluurp-website` (private): the website, with the docs, itself a Sluurp app, and the browser tests of the website and the examples. Run it with `sluurp serve --public ../sluurp-website --public todos=../sluurp-examples/todos/app --public sheet=../sluurp-examples/sheet/app`.
- `../sluurp-examples` ([SluurpHQ/examples](https://github.com/SluurpHQ/examples)): the examples.
- `../sluurp-mikro-school` (private): MikroSchool, with its own tests.

Each finds this checkout beside it for the binary (`SLUURP_REPO` or `SLUURP_BIN` to say otherwise). This repository's own browser tests are in `e2e/`.

## Why SQLite, and not Postgres or CockroachDB

The value on offer here is *one binary, one file, zero ops*, and that comes
from an embedded database. A backend that first requires you to stand up
Postgres has given that away before it starts, and is competing in a crowded
field on someone else's terms.

So storage sits behind the [`Storage`](src/storage/mod.rs) trait with SQLite as
the shipped implementation. Specifically:

- **CockroachDB is out.** It is Go, so there is no library form to embed, and
  since v24.3 the self-hosted Core edition is gone: it is source-available with
  redistribution restrictions, which a backend shipped as one binary cannot bundle.
- **pgrust** (Postgres reimplemented in Rust) is real and progressing fast, but
  it is AGPL-3.0, says plainly "do not put data you care about in it", and its
  embeddable build is still a roadmap item.
- **Turso** (the Rust SQLite rewrite) is the likely future engine — MIT,
  in-process, file-format compatible, with async I/O and MVCC writes. Swapping
  it in is a driver change rather than a migration, which is exactly why the
  trait exists.
- **Postgres** stays the escape hatch for installs that outgrow a single file.
  Cockroach is Postgres wire-compatible, so anyone who truly needs it can point
  that driver at it without Sluurp supporting it explicitly.

## Design notes

**Collections are real tables.** Creating a collection runs DDL, so SQLite's own
indexes, uniqueness and query planner do the work. Identifiers are
validated to `[a-z_][a-z0-9_]*` before they reach DDL rather than quoted and
hoped.

**Filters compile, they don't interpolate.** `status = "open" && priority > 2`
is lexed and parsed into a SQL fragment with bound parameters; unknown column
names are rejected before any SQL is built. See [`filter.rs`](src/storage/filter.rs).

**Projects are the unit of tenancy — and later of sharding.** Each project is a
separate database file, and no query can span two of them. That makes eventual
multi-node operation a routing problem (move a file, update a map) rather than a
distributed-join problem. Select one with the `X-Sluurp-Project` header or
`?project=`.

**Non-determinism is behind a seam.** Nothing calls `SystemTime::now` or a
thread RNG directly; both go through [`sys.rs`](src/sys.rs). Tests already run
on a fixed clock and sequential ids. This is cheap now and impossible to
retrofit once replication exists — see *Testing replication* below.

## Auth and API rules

A collection declared `"type": "auth"` gets `email`, `password_hash` and
`verified` columns, plus login endpoints. Passwords are argon2; tokens are
HS256 bearer tokens signed with a **per-project** secret, so a token is
worthless against another project. `password_hash` is stripped at the one
point every read passes through, so no route can leak it.

**One person, several applications.** `_users` is the built-in collection a
person *is*: an address, a password, whether the address is confirmed. An
application keeps what it knows about them in its own collection, declared
`"extends": "_users"`:

```json
{ "name": "users", "extends": "_users",
  "schema": [{ "name": "org", "type": "relation", "relation": "orgs" },
             { "name": "staff", "type": "bool" }] }
```

One row here for one row there, under the same id — so `@request.auth.id =
author` goes on meaning what it meant, and `@request.auth.staff` reads the
application's own column. A record still looks like one thing: `email` and
`verified` are read through a view, so filters, sorts and rules say `email`
without knowing which table it is in. Sign-in, OAuth, LDAP and invitations
point at the application's collection and are answered by the identity, which
is what makes federation something a server does once rather than something
every application reimplements. Somebody Sluurp knows who has no profile in
an application cannot sign in to it, and is refused as though they had no
account — saying otherwise would tell an anonymous caller where somebody
does have one.

Access is governed by five rules per collection, written in the same language
as list filters with `@request.auth.*` in scope:

```json
"rules": {
  "list":   "@request.auth.id != null",
  "view":   "@request.auth.id != null",
  "create": "@request.auth.id != null",
  "update": "@request.auth.id = author",
  "delete": "@request.auth.id = author"
}
```

Rules are enforced *in the same SQL that fetches the rows*, not afterwards.
That matters for three reasons: pagination counts stay correct, no code path
can forget to filter, and the rule can reference other columns of the row.

- **An absent rule means superuser only** — the default for any collection
  created without one.
- **`""` means public.**
- **List rules filter; they do not refuse.** An unauthorised caller gets an
  empty page.
- **View, update and delete answer 404, not 403,** so a rule cannot be used to
  probe whether a record exists.
- **Create, update and delete re-check the row after writing,** inside the
  transaction. A write that would move a row out of the caller's reach is
  rolled back.

Schema changes and imports always require a superuser. Bootstrap one with the
`superuser` command, or through the admin UI's installer, which closes itself
once an administrator exists.

## API

| Method | Path | |
|---|---|---|
| `GET` | `/api/health` | |
| `GET` | `/api/projects` | |
| `POST` | `/api/superusers/install` | first administrator only |
| `POST` | `/api/collections/{name}/auth-with-password` | |
| `POST` | `/api/collections/{name}/auth-refresh` | |
| `GET` `POST` | `/api/collections` | superuser |
| `GET` `DELETE` | `/api/collections/{name}` | superuser |
| `GET` `POST` | `/api/collections/{name}/records` | `?page=&perPage=&sort=&filter=` |
| `GET` `PATCH` `DELETE` | `/api/collections/{name}/records/{id}` | |
| `POST` | `/api/import` | superuser |

Field types: `text`, `number`, `bool`, `email`, `url`, `date`, `json`,
`select`, `relation`, `file`. Collections may also declare composite (and
composite unique) indexes.

## Seeding

Files under `seeds/` in a bundle are applied in filename order:

```text
seeds/
  01_schema.json   collections and fixed rows — an import document
  02_pupils.js     generated volume, running in the sandbox
```

```bash
sluurp app seed demo
```

The data that makes an app demonstrable travels with the app, is reviewed with
it, and rolls back with it. Numbering is how a seed says it depends on an
earlier one.

Seeding is the one operation here whose purpose is to **invent** data, so a
channel named `prod`, `production`, `live` or `main` is refused unless you
pass `--force`. Cheap to type, impossible to do by accident.

## sluurp/ui — signals, templates, two-way binding

A small reactive library, served at `/sluurp-ui.js`, for the parts of a page
that are the client's business rather than the server's.

```js
import { signal, computed } from "@sluurp/twist/signals";
import { html, mount, bind, on, each } from "sluurp/ui";

const name = signal("Edna");
const loud = computed(() => name().toUpperCase());

mount("#app", () => html`
  <input ${bind(name)}>
  <p>Hello ${loud}</p>
  <button ${on("click", () => name.set(""))}>Clear</button>
`);
```

Svelte 5's runes are the nicest spelling of this, but `$state` is a *compiler*
feature. With no build step the same semantics have to be reached at runtime,
so a signal is called rather than read — `name()`, not `name` — which is Vue's
`ref` model wearing Svelte's vocabulary.

Updates are fine-grained: a template is parsed once and each interpolation
remembers the text node or attribute it produced, so changing `name` rewrites
one text node. There is no virtual DOM. `each` is keyed, so reordering keeps a
row's node — and therefore its focus and selection — while a row whose data was
replaced is rebuilt, because a plain field like `todo.done` is not a signal and
nothing else would re-run.

**No shadow DOM**, deliberately: shadow roots would cut components off from the
page's stylesheet, complicate labels and `aria-*` across the boundary, and sit
badly beside live views, which patch ordinary server-rendered HTML.

It coexists with the rest:

- **Live views** leave `sluurp-ignore` regions alone, so a component inside a
  server-rendered page keeps its DOM across patches.
- **Hot reload** replaces the page, so `persisted("key", initial)` gives a
  signal that survives the reload for anything you would be annoyed to retype.

## Live views

A file at `views/<name>.js` is a server-rendered component. State lives on the
server; the browser sends events and receives only what changed.

```js
export const rule = "@request.auth.id != null";

export function mount(ctx) { return { count: 0 }; }

export function render(state, html) {
  return html`<button sluurp-click="bump">Clicked ${state.count} times</button>`;
}

export function handle(event, payload, state, ctx) {
  return event === "bump" ? { ...state, count: state.count + 1 } : state;
}
```

```html
<script type="module">
  import { mount } from "sluurp/live";
  await mount("#app", "counter");
</script>
```

**The diff rests on `render` being handed a tagged template.** JavaScript
already separates a template's literal parts from its interpolated values, so
`html` receives them apart:

```text
html`<b>${name}</b> is ${age}`  ->  statics  ["<b>", "</b> is ", ""]
                                    dynamics [name, age]
```

Statics never change between renders, so only dynamics are compared and only
the differing ones are sent. A counter going from 41 to 42 puts three bytes on
the wire. None of this needs a template parser — the language did the parsing.

Values are escaped in the tag function, so `${user.name}` is safe by
construction and a view author cannot forget. `raw()` opts out deliberately.

The browser patches rather than replaces: a walk that reuses nodes, keeps
attributes in step, and leaves the field you are typing in alone. Replacing
`innerHTML` would be simpler and would destroy focus, selection and unsent
input — which is exactly what a live page must not do.

**This is not a CRDT.** Two people editing one field still overwrite each
other, because the server applies events in the order it receives them. That
is right for server-authoritative UI and wrong for collaborative documents.

## Endpoints in JavaScript

A file at `functions/<name>.js` inside an app's bundle becomes
`/api/fn/<name>`. It lives in the bundle, so it is committed with the app,
versioned with it, and **rolls back with it** — which is the reason to put it
there rather than in a database row.

```js
export const rule = "@request.auth.id != null";
export const method = "GET";

export default async function (ctx) {
  const page = await ctx.collection("absences")
    .list({ filter: `user = "${ctx.auth.id}"` });
  return { absences: page.totalItems };
}
```

Two properties matter more than the feature:

- **Access is declared in the language you already write rules in.** The `rule`
  export is checked before the function runs, with the same `@request.auth.*`
  terms. No rule means superuser-only, matching a collection without rules.
- **A function holds no privileges of its own.** Every collection call runs as
  the caller, so collection rules still apply — a function cannot be used to
  read past them — and it runs in the app's pinned project, so it cannot reach
  another app's data.

The sandbox is QuickJS with nothing injected beyond `ctx`: no filesystem, no
network, no `fetch`, no `process`. A memory ceiling and a five-second deadline
are enforced by an interrupt handler, so an endless loop is stopped rather than
holding a thread.

## Files

`file` fields store a filename; the bytes live under
`<data dir>/storage/<project>/<collection>/<id>/<field>/`.

| Method | Path | |
|---|---|---|
| `POST` | `/api/files/{collection}/{id}/{field}` | multipart, part named `file` |
| `GET` | `/api/files/{collection}/{id}/{field}` | |
| `DELETE` | `/api/files/{collection}/{id}/{field}` | |

Permission is never decided separately: an upload goes through `update_record`
and a download through `get_record`, so the collection's rules apply exactly as
they do to any other write or read. Filenames are reduced to a safe final
component, and uploads are capped at 32 MiB.

## Realtime

```js
const events = new EventSource("/api/realtime?subscribe=absences,messages");
events.addEventListener("record", (e) => {
  const { action, collection, record } = JSON.parse(e.data);
});
```

Events are filtered per subscriber rather than broadcast: before a record
reaches a stream it is re-read with *that subscriber's* identity, so view rules
decide what each connection sees and the payload is the same field-filtered
record the REST API returns. Deletions are trickier — once a row is gone there
is no way to ask who was allowed to know it existed — so the audience for a
delete is computed *before* the row is removed.

## Apps: many per process, each pinned to its data

An app binds a name to one project, one channel, and optionally a hostname.

```bash
sluurp app add school --project springfield --channel prod --host school.example.com
sluurp app add clinic --project clinic     --channel prod --host clinic.example.com
sluurp serve --apps
```

One process now serves both, choosing by the request's `Host`.

**The hostname decides the project, and the request does not get a say.** A
page served at `school.example.com` can only reach Springfield's data, whatever
it puts in `?project=`. Before this, rules alone stood between an app's pages
and another app's project — which held, but had the decision in the wrong
place.

Isolation is already meaningful at the project level: separate database file,
separate uploads directory, separate administrators, and a **separate signing
secret**, so a token from one project does not merely lack permission in
another — it fails verification. Two apps share data only by being pointed at
the same project, which is the explicit opt-in.

Where no app claims the hostname, `?project=` and `X-Sluurp-Project` work as
before. That is what keeps the admin UI and a plain `--public` directory usable.

## Publishing from a repository

```bash
sluurp app add school --repo https://github.com/you/school --branch main                       --subdir app --channel prod
sluurp app sync school
```

A sync clones the branch, bundles the subdirectory and moves the channel. It
is simpler than the hosted equivalents because a Sluurp-enabled app has no
build step — "building" is reading a directory — so there is no build
container, no toolchain detection and no build cache to get wrong.

Everything flows into machinery that already exists. Bundles are
content-addressed, so a sync of unchanged content stores nothing and moves
nothing; the channel move is the same pointer write as a manual deploy; and a
bad release is undone by the same `sluurp rollback`. A branch maps onto a
channel, so per-branch preview environments are a second `app add` rather than
a feature.

For automatic publishing, point a webhook at `/api/hooks/git/{app}`. GitHub's
`X-Hub-Signature-256` and GitLab's `X-Gitlab-Token` are both accepted, checked
against the app's own secret — the caller is a git host with no account here,
so it authenticates with something it was given rather than a Sluurp token.

Two things worth knowing: a shallow clone is attempted and quietly falls back
to a full one, because not every transport supports shallow; and checkouts are
deleted afterwards including the read-only files git leaves behind, which
otherwise defeat a recursive delete on Windows and fill the temp directory one
sync at a time.

## Watching it run

The admin UI's **System** view plots what a server operator needs: requests and
errors per minute, response time, storage per project, busiest routes, and the
release state of every channel — with a **roll back** button beside each one,
since the moment you want a rollback is rarely the moment you want a terminal.

Metrics are per-minute buckets held in memory and flushed to the control-plane
project once a minute, so history survives a restart without anyone running a
time-series database next to a single binary. Old buckets are pruned. Nothing
on the request path touches the database: counters are atomics and the bucket
ring is a short deque.

Route labels are keyed by *shape* — `/api/collections/:name/records` — so ids
never become distinct labels and the map cannot grow with traffic.

`GET /api/admin/stats` returns the whole picture in one superuser-only request.

## Cost per request

Three things determine whether a node carries thousands of connections or
buckles:

- **Authenticating is free of database trips.** The project's signing secret is
  read once; a record's `token_key` is cached for five seconds and dropped
  immediately when that record is written, so a password change still revokes
  its sessions at once. An authenticated list request is one trip to the
  database, not three.
- **Realtime events are grouped before any query runs.** A view rule that never
  mentions `@request.` gives the same answer to everyone, so it is evaluated
  once and the result fanned out; a thousand anonymous subscribers cost one
  read rather than a thousand. Only genuinely viewer-dependent rules pay per
  identity, and identical identities still share.
- **The connection pool follows CPU count**, since WAL lets readers run
  concurrently and the pool should not be the thing capping them.

`tests/it/realtime_scale.rs` and `tests/it/request_cost.rs` assert these as counts,
not timings, so a regression shows up as a failure rather than as a slow
afternoon.

The remaining ceiling is SQLite's single writer: reads scale with cores,
writes serialise.

## Schema migrations

Migrations are a `const` list of Rust functions compiled into the binary, not
`.sql` files read from disk, so a release ships as one file with no migration
directory beside it. Opening a project applies whatever that database has not
seen, each in its own transaction, recorded in `_migrations`.

```bash
sluurp migrations            # what this project has applied
```

Two rules keep this safe across the spread of installations a released binary
meets: migrations are **append-only** (never edited or renumbered once
shipped), and each is **idempotent**, because databases that predate the ledger
replay the list from the beginning. A database written by a *newer* binary is
refused rather than downgraded.

## Building a frontend without a build step

`--public <dir>` serves a frontend at `/`. Sluurp injects two things into every
HTML page it serves:

- **An import map**, so modules can `import { Sluurp } from "sluurp"` instead
  of hard-coding a path. Its `imports` in the served directory's `sluurp-deps.json`
  add your own bare specifiers — a framework from a CDN, say — and they are
  merged in. A page that declares its own import map keeps it.
- **Hot reload.** Editing a file updates the open page: a stylesheet is swapped
  in place with no reload at all, and anything else reloads while carrying
  scroll position and form state across, so you land back where you were.
  `--no-hot-reload` turns it off.

True module-level HMR needs a module graph and an `import.meta.hot` hook, which
is a bundler's job; without one, this is the honest ceiling.

## Browser client

The binary serves an ES module at `/sluurp.js`, so a frontend needs no package
install and no build step:

```js
import { Sluurp } from "/sluurp.js";

const sluurp = new Sluurp();
await sluurp.collection("users").authWithPassword(email, password);
const page = await sluurp.collection("absences").list({
  filter: 'morning = true',
  sort: "-created",
});
```

`--public <dir>` serves a frontend at `/`, with unknown paths falling back to
its `index.html` so a single-page app can own its routing.

## The school acceptance test

Rather than synthetic fixtures, the test suite provisions a real application's
data model, a multi-organisation school system, and drives its actual
workflows: the daily absence register, composite uniqueness of one entry per
pupil per day, custody relationships, and cascade deletes.

```bash
cargo run -- import tests/fixtures/school.schema.json
cargo test
```

Porting it surfaced three gaps that a synthetic fixture would not have:
relation fields, composite unique indexes, and cycles between collections
(`classes.responsible` ↔ `users.class`). All three are now handled.

## Roadmap

1. **Collections, REST, admin UI** — done.
2. **Auth, rules, files, realtime, hosting** — done.
3. **Replication** — `openraft`, multi-node HA, every node holding a full copy.
4. **Distribution** — `chitchat` gossip for membership plus a project router,
   so projects spread across nodes. Clustering is a flag, not a second
   product: `sluurp serve --join node1:8090`.
5. **Client sync** — offline-first replicas.

### Postgres wire protocol

Planned for stage 2–3: a `pgwire` listener so `psql`, DBeaver, TablePlus,
Metabase and Grafana can connect to Sluurp directly. Read-only first —
the bulk of the work is emulating enough `pg_catalog` to satisfy the
introspection queries GUI clients issue on connect.

Writes would have to route through the same validation path as the REST API,
or they would bypass field coercion, relation checks and (once it exists)
realtime notification. DDL stays out: collection metadata is richer than
`CREATE TABLE` can express.

### Testing replication

Stage 3 has no meaning without a way to test it, and the approach constrains the
design, which is why `sys.rs` exists already:

- **Deterministic simulation.** Clock, RNG and transport behind traits, so a
  seeded simulator can run a whole cluster in one process, inject partitions and
  crashes, and replay a failure byte-for-byte from its seed. This is how
  FoundationDB, TigerBeetle and Turso test; it cannot be bolted on afterwards.
- **In-process multi-node tests.** N nodes as tokio tasks over an in-memory
  transport — the day-to-day workhorse, fast enough for CI.
- **Real-process tests.** Actual binaries on real ports, killed and partitioned,
  to catch what in-process tests cannot: startup, packaging, recovery.
- **Linearizability checking.** Jepsen-style history validation once there is
  something worth disbelieving.

## One binary per app

```bash
sluurp compile ./myapp --out myapp
./myapp
```

The app's files are appended to a copy of the server, which serves them when
it is run. Nothing is installed to make one and nothing is installed to run
one; cross-compiling is appending to a different base binary.

Run with no arguments it takes `127.0.0.1` and the first free port from 8080,
prints where it landed, and opens a browser. Reaching it from anywhere else is
a decision somebody has to make out loud:

```bash
./myapp --listen 0.0.0.0:8080
```

An app is not only its files. A `schema.json` beside the app directory — or
inside it, or named with `--schema` — is packed in and applied the first time
the binary is run, and only then: a second run is somebody reopening their
application, not a fresh install. Without it, compiling the frontend of
anything with a data model produces a binary that serves a page and then
answers every request with "collection not found".

```bash
sluurp compile wiki/app --out wiki   # in github.com/SluurpHQ/examples
./wiki
```

Data goes to the platform's application directory keyed by the binary's name,
not to wherever the file happened to be run from — `--dir` overrides it.

## License

Sluurp is open source under the [MIT License](LICENSE).

## Third-party licenses

Native libraries are compiled in, and their terms all permit it:

| | |
|---|---|
| **Bun** | MIT |
| **SQLite** | public domain |
| **libgit2** | GPL-2.0 **with a linking exception** |
| **zlib** | zlib license |

TLS comes from the platform. On Windows libgit2 uses the system stack and no
OpenSSL is linked at all; on Linux it links the system OpenSSL (Apache-2.0 as
of 3.x), which is therefore a build dependency there rather than something
vendored in.

## Running more than one node

A live view is stateful: its state and its event stream belong to the node
that created them. Behind a load balancer, tell each node where it can be
reached:

```bash
sluurp serve --addr 0.0.0.0:8090 --advertise https://node-a.internal:8090 --node-id a
sluurp serve --addr 0.0.0.0:8090 --advertise https://node-b.internal:8090 --node-id b
```

Every node needs the same `--dir`, on storage all of them can read and write.
That is the part to get right, and the part with real constraints — see
**Sharing the data directory** below.

A mount sets a `sluurp_node` cookie. Configure the balancer to pin on it and
a tab stays on one node:

```nginx
upstream sluurp {
    server node-a.internal:8090;
    server node-b.internal:8090;
    sticky cookie sluurp_node;   # nginx plus; `hash $cookie_sluurp_node` otherwise
}
```

Forwarding is the safety net, not the plan. A request for another node's
session is passed to it rather than refused, so a misconfigured balancer is
slow rather than broken. Without `--advertise` a node keeps its own sessions
and a stray request is answered with "start again" — which the page does.

A node that stops heartbeating for 45 seconds stops being forwarded to. Its
sessions go with it and the browser re-mounts, rebuilding state from the
database; nothing is lost but the reader's scroll position.

## Sharing the data directory

SQLite is a file, so "sharing the database" means sharing a filesystem, and
not every filesystem will do.

**Works:** a local disk with one node. A block device (EBS, a SAN LUN, a
cloud disk) attached to one machine at a time.

**Works with care:** a filesystem with working POSIX advisory locks — a real
NFSv4 mount with locking enabled, a clustered filesystem. SQLite's locking is
only as correct as the locks underneath it.

**Does not work:** NFSv3, SMB/CIFS, and every object store pretending to be a
filesystem. SQLite's own documentation is blunt about this, and the failure is
not an error — it is two nodes both believing they hold the write lock, and a
database that is quietly wrong afterwards.

The shape that avoids the question entirely is one writer per project. A
project is a separate file and nothing in the query path spans two, so
projects can be split across nodes and each node owns its own. That is the
direction this is built for; sharing one directory between nodes is the
convenient case, not the designed one.
