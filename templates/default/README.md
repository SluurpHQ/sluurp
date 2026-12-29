# {{title}}

A [Sluurp](https://sluurp.org) app.

```sh
sluurp serve --public .
```

Then open http://127.0.0.1:8090. The admin is at http://127.0.0.1:8090/_/.

- `routes/`: pages, one file each, drawn on the server (`index.tsx` is `/`, `about.md` is `/about`)
- `components/`: React components; those marked `"use client"` run in the browser too
- `functions/`: endpoints at `/api/fn/<name>`
- `schema.json`: the collections, their fields and their rules

Add components from the kit with `bunx shadcn add @sluurp/<name>`. See https://sluurp.org/docs.
