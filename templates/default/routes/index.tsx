// A page drawn on the server: no JavaScript is sent for it.
import { Card } from "@/components/ui/card";

export default async function Home() {
  const todos = await server.collection("todos").count();
  return (
    <>
      <h1 className="text-3xl font-semibold">{"{{title}}"}</h1>
      <p className="text-muted-foreground">
        Edit <code>routes/index.tsx</code> and save: the page updates by itself.
      </p>
      <Card className="flex flex-col gap-2 p-4">
        <a className="font-medium underline" href="/todos">{todos} todos</a>
        <span className="text-sm text-muted-foreground">A list kept in the database, live in every open tab.</span>
      </Card>
      <ul className="list-disc pl-5 text-sm">
        <li><code>routes/</code>: pages, one file each (<code>.tsx</code> or <code>.md</code>)</li>
        <li><code>components/</code>: React components; <code>"use client"</code> ones run in the browser too</li>
        <li><code>functions/</code>: endpoints at <code>/api/fn/&lt;name&gt;</code></li>
        <li><code>schema.json</code>: collections, fields and who may read or write them</li>
        <li>The admin is at <a className="underline" href="/_/">/_/</a></li>
      </ul>
    </>
  );
}
