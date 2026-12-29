# Hot lab

A React app bundled by Bun, for checking hot reload: one section per kind of
edit it has to survive, each holding state (a count) and showing a marker,
`"v:N"`, from its own file.

`e2e/tests/hot-lab.spec.js` serves a copy with hot reload on, edits every
marker in turn, and asserts each edit shows without a reload and keeps every
count; then a file added, deleted, missing, saved before what it imports, and
a syntax error.

A new case is a file in `scenarios/` with a `"v:1"` marker and a `<Count />`,
a row in `SCENARIOS` in `app.tsx`, and its path in the test's `EDITS`.
