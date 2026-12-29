# Sluurp swarms: design

Many Sluurp servers acting as one: any node takes reads, one node takes the writes, a node can be lost without losing data, and adding one is a single command. Written 2026-10-01, rewritten 2026-12-22 to what is built.

The first design ran writes on every node and merged them (hybrid logical clocks, per-column last writer wins, `conflicts`, counters). That was dropped: it cannot keep a unique value unique, and it makes every row the same everywhere only in the end. What is built instead is one writer (the Raft leader) and the pages SQLite wrote, copied byte for byte to every other node. It is in `src/swarm/data.rs`; the phases below say what is done and what is not.

**Phase 1 as built.** `sluurp cluster init --cluster-addr host:7946` makes the CA, this node's certificate and a join token; `sluurp serve --join <token> --cluster-addr host:7946` (or `SLUURP_JOIN`) joins; `sluurp cluster status` and `sluurp cluster token` ask the running node. Raft is openraft 0.9 with its log in `<dir>/swarm/raft.db`; the leader admits nodes (a join asked of another node is passed to it), signs their certificate from their request, adds them as learners and promotes caught-up learners to voters (3, or 5 from 7 nodes); a learner is promoted once it has said which SQLite it runs, and never one whose engine is older than the leader's (see section 2). Each node says its version, its SQLite and its apps' data models as it starts (`node:<id>` in the agreed state). Leadership moves without stopping the leader (`sluurp cluster lead`, a voter takes the vote and the others elect it). The cluster port is HTTPS with client certificates; only `/swarm/ca` and `/swarm/join` answer without one. Not yet: SWIM gossip, the node-to-node WebSocket, token rotation from the CLI, and draining a node.

**Phase 2 as built** (`src/swarm/files.rs`, test `e2e/tests/swarm-files.spec.js`). Contents by SHA-256 in `<dir>/swarm/blobs/`; the file index (key → hash, size) is agreed through Raft. Placement is rendezvous hashing over the members, one per zone first; `copies` in the cluster config, 3 by default. An upload is fsynced here and answered once a quorum holds it (2 of 3); the rest follow. Every node pings the others every 2 s; the leader takes out a node silent longer than the grace period (`SLUURP_SWARM_GRACE`, 10 min), never so many that a majority goes. Each node, every minute (`SLUURP_SWARM_TICK`), fetches what placement gives it and it lacks (that is the repair), re-hashes a slice of what it holds (scrubbing), and removes contents nothing has referred to for the grace period. Record files (`/api/files/…`) and backups go through it; a download missing here is fetched from a holder and kept; the backups list fetches the backups other nodes took. Pieces: a file is kept whole, once; its pieces are 4 MB regions of it, each with its own hash (in the file index), read from the file as another node asks, written in place at their offset by the node receiving them, and the whole checked against its hash before it is kept; a node fetching a file asks different nodes for different pieces at once. Not yet: streaming (a file is still read whole into memory at its ends), a cache budget for files kept here though placement doesn't give them to this node, and erasure coding.

**Phase 3 as built** (`src/swarm/data.rs`, tests `e2e/tests/swarm-data.spec.js` and `e2e/tests/swarm-clock.spec.js`). One writer: only the Raft leader writes a project's file. A request that may write reaching another node is passed to the leader (`swarm::forward_writes`), and a connection on any other node refuses any commit that did not come from the log (SQLite's commit and WAL hooks, through the C API). So a cron, a job, or server code that writes must run on the leader for its write to exist.

A transaction is the pages SQLite wrote: the leader reads back what its commit changed, as one LTX file, and proposes that as the Raft entry; every node applies it. Nothing is therefore evaluated twice, and a write is answered once a majority has stored it. Section 2 has the rest: which writes are covered, why this needs no clock-pinning VFS and no statement rewriting (rqlite needs both, because it replicates statements; `e2e/tests/swarm-clock.spec.js` holds the difference), what a node does when its copy is not where an entry starts, the checksum comparison every fifth tick, and how rooms are passed between nodes.

A `CURRENT_TIMESTAMP` in a read is that node's clock, as `datetime('now', 'localtime')` is its zone: the data is the same everywhere, what a query says about "now" is not.

Two things a page copy cannot fix, and both are the operator's: every node must run the same SQLite (a node whose engine is older than the cluster's agreed `sqlite` refuses to start, and is not made a voter, with `cluster status` showing each node's), and a clock that is wrong on the leader stores wrong times until it is fixed.

Not yet: compacting the Raft log (a node that joins replays every entry), and replication of the control database (`_system`: apps, deploys) and of `--attach` databases, which are each node's own for now.

**Sluurp's own data, as built** (`_node` in `src/storage/node.rs`, `src/swarm/data.rs`, test `e2e/tests/swarm-own-data.spec.js`). A project's file is the same on every node, so everything in it travels on its pages: Sluurp's settings, migrations, encryption keys and sealed keys, payments, invites, two-factor, the collections' definitions, and their full-text and vector index tables. What is each node's own is kept out of that file, in `_node/<project>.db`, attached to every connection as `_node`: the request log, metrics, node presence, an OAuth sign-in under way, a migration running on this node, a dev tool's plugin files. A single server keeps the same tables (migration 6 moved them out), so a data folder restored from one node is whole.

**Plugins in a swarm, as built** (`src/swarm/plugins.rs`, `src/vfs.rs`, test `e2e/tests/swarm-plugins.spec.js`). An app's plugin files are rows of `_plugin_files` in the project, so they travel as every other row does, on the leader's pages; each node serves them from memory and reads them again as a change is applied. Installs, updates and removals therefore run on the leader (`/api/plugins`, forwarded like every write); the `sluurp plugin` commands refuse on a swarm's node and say to use the admin's Marketplace. A dev tool (`"dev": true` in `plugin.json`: the Storyboard, Hawkeye) never travels: its files are each server's own (`__plugin_files_local` in `_node`), and in production it does not run at all. What a plugin fetches for itself is each node's own: the ai plugin's GGUF model, given as a Hugging Face address, is fetched once by each node into `<data>/models`, and kept loaded there (`Sluurp.wasm.keep`, a pool of instances).

**Upgrades and migrations, as built** (`apply_app_schema` and `model_code` in `src/lib.rs`, test `e2e/tests/swarm-migrations.spec.js`). The leader alone makes the data model (`schema.json`, routes' own data, the app's and its plugins' migrations); what it changes reaches every node through the log, and it agrees the model's fingerprint (`migrated@<app>`, a hash of those files, named from the app's folder). A follower never migrates: at start it says its version and fingerprint (`node:<id>`, shown by `cluster status`), and holds its API until the agreed fingerprint is its own (a request waits up to a minute, then 503 with Retry-After). A node that becomes leader with newer code makes the model itself. An install that brings migrations agrees the new fingerprint. Done by hand, an upgrade is, node by node:

1. Each follower in turn: stop it, put the new version (binary and app) in place, start it. It waits, named in `cluster status` as "waiting for the leader's data model"; the others serve.
2. The leader last: stop it. An upgraded node is elected, makes the model, and every upgraded node serves; then start the old leader with the new version.

`sluurp cluster upgrade` does it with less downtime still: a fresh data folder joins and catches up, `--start` starts the new release on it, it takes the lead and makes the model, then the old node leaves and `--stop-old` stops it; a failure before the handover rolls back. A voter can take the lead without the leader stopping (`sluurp cluster lead`; the leader gives up its vote and the others elect the new node). Nothing serves code against a model it was not made for, and nothing acknowledged is lost: every write was on a majority before it was answered. Not yet: old code told apart from new when a migration is only additive.

## Goals

- **Set up like Docker Swarm or CockroachDB.** `sluurp cluster init` on the first machine prints a token; `sluurp serve --join <token>` on every other. No config files, no external coordinator (no etcd, no ZooKeeper, no shared folder, no NFS).
- **Fast where it can be.** Reads are always local (SQLite on the node's own disk). Writes are not: a write reaching any node is passed to the leader if it is not the leader, and is answered once a majority has it. That costs a round trip and is the price of one truth; a node that keeps one copy of an app's data cannot also take its writes.
- **Correct where it must be.** Every write is on a majority before it is answered, so a unique value stays unique, a balance cannot go negative between nodes, and a node lost does not lose an acknowledged write. What was given up for that is local-first writing: the side of a split without a majority takes no writes at all (it still reads).
- **Durable files.** Every uploaded file kept on 3 nodes by default, in different zones when there are zones, repaired automatically when a node dies, checked for bit rot.
- **Nothing changes for a single node.** One server without `--join` works exactly as today.

## What exists, and what we take from it

| System | Model | What we take |
|---|---|---|
| rqlite, dqlite | Raft over SQLite, one writer | One writer and a majority before the answer; not its statement replication (pages instead) |
| LiteFS | Ship the write-ahead log from one primary | The pages of the WAL as the unit of replication; snapshots for a new node |
| cr-sqlite, Corrosion (Fly.io) | CRDT per column, every node writes, gossip | Nothing: with two writers a unique value cannot be kept unique on two nodes at once |
| CockroachDB | Raft per range, rebalancing, zones | Placement by zone, repair after a grace period |
| Docker Swarm | Managers (Raft) and workers, join tokens, mutual TLS | The join flow, a few voters and many learners |
| Ceph, MinIO, SeaweedFS | Content-addressed objects, placement by hashing, scrubbing | The file store |

EPaxos and other leaderless consensus protocols were considered and left out: faster only when writes rarely conflict, and much harder to get right.

## Layers

```
            ┌────────────────────────────────────────────────┐
  writes    │ A project's SQLite file: the leader writes,    │
            │ its commit's pages are the log entry, and      │
            │ every node applies them, byte for byte         │
            ├────────────────────────────────────────────────┤
  agreed    │ Raft (openraft): members, roles, config,       │
            │ that same log of pages, schema and app         │
            │ deploys, the file index, who does the work     │
            ├────────────────────────────────────────────────┤
  copied    │ Blob store: files by SHA-256, placed on 3      │
            │ nodes, repaired, scrubbed                      │
            ├────────────────────────────────────────────────┤
  found     │ SWIM gossip (foca): who is up, where,          │
            │ its zone, its free disk                        │
            └────────────────────────────────────────────────┘
  All node-to-node traffic: mutual TLS with the cluster's own CA, on one cluster port (7946).
```

The pages of the first row are the entries of the second, so "the project's file" and "what the cluster agreed" cannot disagree. The gossip row is the only one not built.

## 1. Forming a cluster

- `sluurp cluster init` makes the cluster: an id, a certificate authority (an ECDSA P-256 key, kept in the agreed state, so every node holds it), this node's certificate, and the first Raft voter. It prints a join token: the cluster id, a seed address, the CA's fingerprint and a secret (`SWMTKN`-style; rotating it from the CLI is not built, though the agreed state carries it).
- `sluurp serve --join <token>` connects to the seed. It checks the seed's certificate against the fingerprint, proves the secret, and gets back a certificate signed by the CA. From then on every connection is mutual TLS; a stolen token without the secret gets nothing.
- Roles follow Docker Swarm: the first 3 nodes (5 from 7 nodes up) are Raft voters, the rest learners that follow the log without voting. A node that has caught up is promoted; one silent for longer than the grace period is taken out, never so many that a majority goes.
- `--zone eu-1a` (any label) tells placement what fails together; it travels with the node's membership.
- Who is up: every node pings the others every 2 seconds over the cluster port, and the leader takes out those the grace period has passed (see `SLUURP_SWARM_GRACE` in phase 2). SWIM gossip (`foca`, not a dependency yet) would hear of a loss in a couple of seconds without every node pinging every other, and would carry free disk. The port speaks TCP only today.
- `src/cluster.rs` (session affinity and forwarding for live views) stays as it is, on top.

## 2. Data: one writer and the pages it writes

Each project keeps its SQLite database on every node, and the file is the same on every node, page for page. One node writes: the Raft leader. A write that reaches another node is passed to the leader before it is run, and a connection there refuses any commit that did not come from the log, so nothing can be written behind the cluster's back.

- **The log entry is the pages.** At the WAL hook the leader reads back what its transaction changed, as one LTX file: the pages SQLite wrote (LZ4-compressed), the file's checksum before and after, and the transactions it covers. That file is the Raft entry, under `Request::Data`. It is applied on every node with `sqlite_dbpage`, in one transaction, so a reader sees the file before the entry or after it (a file that shrank is cut in a second transaction, which readers do not see).
- **Everything that writes is included.** The API, a rule, a hook, a migration, a trigger, a generated column, a full-text or vector index: whatever the leader's SQLite wrote is in the pages. Page 1 travels with its change counter and SQLite version zeroed, since each node's SQLite stamps its own as it commits.
- **Nothing is evaluated twice.** A non-deterministic function is answered once, on the leader: `CURRENT_TIMESTAMP` as a column's default, `datetime('now')` in a trigger, `random()`, `randomblob()`, an extension reading the clock. The answer travels as bytes. This is why there is no clock-pinning VFS and no statement rewriting, as rqlite needs (it replicates statements, so each node re-evaluates them); `e2e/tests/swarm-clock.spec.js` holds it: a node that joins later and the writer after a restart have the same values, down to a millisecond.
- **Sluurp's own times are made in Rust.** `created_at`, `updated_at` and the rest come from `Sys::now` (RFC 3339, UTC), not from SQLite's `CURRENT_TIMESTAMP` (`YYYY-MM-DD HH:MM:SS`), so a column never holds both formats, which do not sort together.
- **A write is answered once a majority has it.** The leader commits to its own disk first (SQLite's `synchronous = FULL`), then proposes the entry, and the statement returns when a majority has stored it. When they have not, the statement fails, but its commit is already on the leader's disk, so that node writes nothing more until it holds the cluster's file again (`st.ahead`) by taking the new leader's copy; its entries do not start where the leader's do.
- **A node out of step takes a whole copy.** An entry whose pre-apply checksum is not the node's is not applied: the node takes an LTX snapshot of the project from the leader in the background and applies the entries that came meanwhile on top of it. A node that joins copies every project first (over `/swarm/copy/{project}`), then follows the log from that position.
- **Like is checked against like.** Every fifth tick the leader holds writes off for a moment, takes each project's checksum from its pages, and asks every other node for its checksum at the same log position. A copy that differs (a file edited by hand, a disk that lost a page) is named in `cluster status` and told to take the leader's.
- **Read your writes.** An answer carries `X-Sluurp-Seen`, the newest log position the node wrote; a request carrying it waits (up to a few seconds) until that node has applied it. Reads themselves are local and may be one commit behind the leader.
- **Hooks and side effects** run once, on the leader, because that is where the write runs. Changes from the log are announced to each node's realtime subscribers, so a subscriber on any node sees every change.
- **Two things are the operator's.** Every node must run the same SQLite: a node whose engine is older than the cluster's agreed one refuses to start, and is not made a voter; `cluster status` shows each node's engine. And a wrong clock on the leader stores wrong times until it is fixed; the order of writes is Raft's, not the clock's.
- **`_changes`** (the history log behind record history and `FOR SYSTEM_TIME AS OF`) stays as it is: whole rows, only for collections that keep history, written by the leader and replicated with the rest of the pages.

Not yet: compacting the log (a node replays every entry when it joins), and replication of the control database (`_system`: apps, deploys) and of `--attach` databases, which are each node's own.

## 3. Realtime, sync and collaboration

Realtime events, `sync` and live collaboration (two people in one spreadsheet, a page edited together, a study room) go through the database: a write, then the event. Behind a load balancer the two people may be on different nodes, and waiting for the page to be applied would make every keystroke late. So in a swarm each of the three takes the shortest path it can:

- **A cluster bus for rooms.** What is said in a room (who is here, typing, cursors, a message to a person) touches no database: the node it was said on passes it to every other node in order (one HTTPS post per peer per message, `src/swarm/bus.rs`) and each delivers it to the same room there. A node silent a few seconds takes its people out. This is built.
- **A write waits for the majority.** A keystroke that is a write to a collection is a Raft entry: it is answered when a majority has it, then each node announces it to its subscribers. On a LAN that is a few milliseconds; across zones it is a round trip to the nearest majority, which no amount of local ordering can hide.
- **A home node per live document.** Not built. The design was: a collaborative document has one home (rendezvous hashing of its id over the live nodes), every editor's connection is forwarded there, edits are ordered in that process at memory speed, and it persists to its database. Today a live document is shared in a room instead (see `bus.rs`), and rooms are shared across nodes.
- **Reading your own writes.** Section 2 has the mechanism. Cookie affinity makes the wait rare, which is what keeps it right when affinity fails.
- **How nodes talk.** Today: HTTPS with mutual TLS, one request per message (the bus, snapshots, digests, pings), and one ordered sender per peer. Not yet: one long-lived WebSocket per pair with channels for the bus, files and Raft; the design is to put CBOR messages on one socket, since WebSockets pass through what a cluster sits behind, and QUIC could replace it later without changing anything above.

## 4. Writes, reads and a split

There is no per-collection `replication` setting: every write takes the same path (section 2), so a unique value is unique, a balance cannot go negative between nodes, and a relation cannot point at a record deleted elsewhere. `?consistent` and `ctx.collection(…).consistent()` do not exist either, because there is nothing local-first to opt out of.

- **A write** goes to the leader, is appended to the log, and returns once a majority has it. It is applied in log order on every node.
- **A read** is local and may be one commit behind. For a read that must not be, the client sends the position of its last write (see section 2) and waits until the node it reached has applied it; a read that must be current with *someone else's* write has no equivalent yet (Raft's read index would give it).
- **A split** leaves the side with a majority taking writes and answering reads; the other side still answers reads and refuses writes with an error that says so. There is no side that keeps writing.
- **The same log** carries the app's data model (migrations, `schema.json`, an app's `.sql`), agreed as a fingerprint so no node serves code against a model it was not made for (see the upgrade steps above), and which node does the work, so a cron or a job runs on the leader alone.

## 5. Files

A single server keeps files under `files/<project>/…`, or in S3, on a folder that in a swarm would have to be shared. In a swarm they live in a blob store each node keeps its share of:

- **Content-addressed.** A file is stored by its SHA-256 (`blobs/ab/cdef…`). The path an app sees (`collection/record/name`, `_fs` for `Sluurp.files`) becomes a row pointing to the hash, replicated like any other row. Identical files are stored once.
- **Placement by hashing.** Rendezvous hashing (highest random weight) of the hash over the live nodes picks where its copies go. Different zones are filled first, so a lost zone never holds all copies. Every node computes the same answer without asking anyone, and adding or removing a node moves only the files it should.
- **Copies.** 3 by default, `copies` in the cluster config. An upload is written and fsynced on the node that takes it, then sent to the others; it is acknowledged once a quorum has it (2 of 3 by default), and the rest follow in the background.
- **Reads** come from the local disk when it has a copy; otherwise from a holder, piece by piece.
- **Repair.** Every node regularly compares what it holds with what placement says, and fetches a file it should hold and does not. This runs every tick (`SLUURP_SWARM_TICK`, a minute). A node that holds a file placement does not give it keeps it; a cache budget for those is not built.
- **Scrubbing.** Each node re-reads and re-hashes a slice of its files every tick. A copy that no longer matches its hash is replaced from a good one.
- **Deleting.** When no key points at a file any more, its copies are removed after the grace period.
- **Large files** are not split: a file is kept whole, and its pieces are 4 MB regions of it, each with its own hash, read from the file as another node asks, and checked against the file's hash before it is kept. Erasure coding (Reed–Solomon, say 4 data + 2 parity) can come later for big, cold files.
- **S3** stays as an option: as the store itself, as it is today, or as a cold tier and backup under the swarm.

## 6. Backups

Backups are files too, and go in the same store:

- A backup is each project's pages as an LTX chain (the first holds every page, later ones what changed), plus the list of file hashes it refers to. It is written as blobs and placed on 3 nodes like any file, in different zones first, so losing the node that made it loses nothing. A restore applies pages.
- File contents aren't copied again: a backup points at the file hashes, which the store keeps alive while any backup refers to them. A backup costs the size of what changed in the databases, not of every upload.
- Backups are made where writes are: on the leader, once, not once per node (`swarm::runs_here`). Schedules and retention are as they are today; being agreed in Raft is not built.
- Restoring is a single server's job: `restore` refuses any data folder that is in a swarm, running or not, because a node put back alone would hold other data than the rest. The way back is an off-site copy: `sluurp backup fetch NAME` brings it into `snapshots/` on a folder that never joined, `sluurp restore` puts it in place, `cluster init` starts the cluster, and the others join. Listing backups works from any node, since a backup this node has no copy of is fetched when asked for. Restoring a swarm's own backup inside it is not built.
- An off-site copy is still worth having: S3 (or another cluster) as a backup target, as today, so a whole lost cluster can be restored. Off-site copies are LTX chains too, encrypted on the server with your passphrase.

## 7. Containers and Kubernetes

The same binary runs on machines, in Docker, in k3s or in any Kubernetes; only how nodes find each other changes.

- **Docker / Docker Swarm / Compose**: `sluurp serve --join <token>` as the command, the token from an env var (`SLUURP_JOIN`) or a Docker secret. Each node needs its own volume for its data.
- **Kubernetes and k3s**: a StatefulSet, so each pod has a stable name (`sluurp-0`, `sluurp-1`, …) and its own PersistentVolumeClaim. A headless Service gives each pod a DNS name; joining through it (`--join dns:sluurp-headless`) is not built: today the token's seed addresses are used. The first pod to find nobody would make the cluster, as `cluster init`. The join secret and the cluster CA's key are in the agreed state today, so every node holds them; a Kubernetes Secret for the two is the plan.
- **Zones** would come from the node's labels (`topology.kubernetes.io/zone`) through the downward API; today `--zone` (or `SLUURP_ZONE`) sets it, and placement spreads copies by it.
- **Probes**: there is one health endpoint, `/api/health`, and it answers as soon as the process does. There is no "caught up and serving" endpoint; a node that holds its API while it waits for the agreed data model answers 503 with Retry-After, so a readiness probe can use that.
- **Scaling down** should drain first: the pod's preStop hook would run `sluurp cluster drain` (not built), and a PodDisruptionBudget keeps a Raft majority up during node upgrades.
- **A Helm chart** (and a plain manifest) does all of the above with one value: the number of replicas. Not built.
- The cluster port (7946, TCP, and UDP once gossip is in) is internal only; the web port goes behind the usual Service and Ingress, with session affinity by cookie as `cluster.rs` expects.

## 8. Operating it

- `sluurp cluster status`: nodes, roles, zones, versions, each node's SQLite (and whether it is older than the cluster's), who is waiting for the data model its code is for, the Raft leader, how far each node is behind it, and any project copy that differs.
- `sluurp cluster lead`: this node takes the lead without the leader stopping (the leader gives up its vote, the others elect this one); `sluurp cluster leave` for a node that is about to stop. There is no `sluurp cluster remove`: a node that is gone for good is taken out by the leader's watch after the grace period.
- Health: `/api/health` answers as soon as the process does; a node whose code is not for the agreed data model holds its API (503 with Retry-After) until it is.
- Backups are asked for through any node and made once, on the leader.
- Rolling upgrades: `sluurp cluster upgrade` moves the cluster to a new release one node at a time, with no downtime and a rollback if the new node does not lead; a node serves nothing against a data model its code was not made for.
- Not built: `sluurp cluster drain` (move the files and the vote away before stopping), `sluurp cluster remove`, an admin Cluster screen, and SWIM gossip.

## Phases

1. **Foundation**: cluster CA and join tokens, the cluster port with mutual TLS, Raft for members and config, `cluster init/join/status`. Built, except SWIM gossip and token rotation from the CLI.
2. **Files and backups**: the blob store, placement, quorum writes, repair, scrubbing, read-through; backups as blobs, off-site as LTX chains. Built; not erasure coding or a cache budget.
3. **Data and realtime**: one writer, LTX page entries, majority before the answer, copies for a node out of step, the drift check, read-your-writes; the cluster bus for rooms. Built; not log compaction, replication of `_system` and `--attach` databases, or a home node per live document.
4. **Agreed model, upgrades and crons**: migrations and app deploys through the log and their fingerprint, `cluster upgrade`, `cluster lead`, crons and jobs on the leader. Built. Not a read index for a current read of someone else's write.
5. **Operations**: zones in placement, pieces, DNS discovery for Kubernetes. Partly: zones in placement and pieces are in; drain, an admin screen, erasure coding, health probes by role, DNS discovery and the Helm chart are not.

## Proving it

Every phase is tested on a cluster of local processes, each test naming the node it talks to, so a request lands where it is sent:

- a collection made through a node that does not lead, a write made through another, read at once from a third with the position the write answered;
- sixty `likes+: 1` through three nodes at once, exactly sixty on every node; one unique value asked for through two nodes at once, one write takes it and every node has the same record;
- a batch whose last request fails leaves nothing behind, anywhere;
- a node killed outright mid-burst: every write answered is on the nodes that stayed, and the old leader comes back identical, row for row;
- a file edited by hand behind the cluster's back: found by the checksum comparison, named in `cluster status`, and replaced with the leader's copy;
- a room across nodes: the same person on two nodes is one member, and what one sends the other hears;
- the clock and `random()` stored once and identical on a node that joins later and on the writer after a restart (`e2e/tests/swarm-clock.spec.js`, four nodes).

Not proven here: a network split (the minority refuses writes; the code path, not a test), a node added under load, and the same in Docker and k3s.

## Crates

`openraft` (Raft), `rustls` and `rcgen` (the cluster CA and certificates), `reqwest` for what nodes ask each other, `sha2` for hashing and the file store, `lz4_flex` for the LTX pages. Still to add: `foca` (SWIM), `reed-solomon-erasure` (if it comes).
