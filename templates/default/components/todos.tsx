"use client";
// Drawn on the server with the page, then taken over by the browser: live, as others add and tick.
import { useState } from "react";
import { useLive } from "@sluurp/react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Checkbox } from "@/components/ui/checkbox";

type Todo = { id: string; title: string; done: boolean };

export async function addTodo(title: string) {
  "use server";
  return server.collection("todos").create({ title, done: false });
}

export async function tick(id: string, done: boolean) {
  "use server";
  return server.collection("todos").update(id, { done });
}

export function Todos({ first }: { first: Todo[] }) {
  const live = useLive<Todo>("todos", { sort: "created_at" });
  const rows = live.ready ? live.rows : first;
  const [title, setTitle] = useState("");
  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim()) return;
    await addTodo(title.trim());
    setTitle("");
  };
  return (
    <div className="flex flex-col gap-3">
      <form className="flex gap-2" onSubmit={add}>
        <Input aria-label="New todo" placeholder="What needs doing?" value={title} onChange={(e) => setTitle(e.target.value)} />
        <Button type="submit">Add</Button>
      </form>
      <ul className="flex flex-col gap-1">
        {rows.map((t) => (
          <li key={t.id}>
            <label className="flex items-center gap-2">
              <Checkbox checked={t.done} onCheckedChange={(done) => tick(t.id, done)} />
              <span className={t.done ? "text-muted-foreground line-through" : ""}>{t.title}</span>
            </label>
          </li>
        ))}
      </ul>
    </div>
  );
}
