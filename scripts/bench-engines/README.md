# The same work in QuickJS (Sluurp) and in Node, Deno and Bun

    node run.mjs; deno run run.mjs; bun run.mjs
    sluurp --dir data serve --addr 127.0.0.1:18099 --public . --no-hot-reload
    curl 127.0.0.1:18099/api/fn/bench

Use a release build of Sluurp. Results are in the docs: Functions, "QuickJS: small, safe, fast enough".
