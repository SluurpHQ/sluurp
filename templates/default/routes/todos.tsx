import { Todos } from "@/components/todos";

export const data = { title: "Todos" };

export default async function Page() {
  const first = await server.collection("todos").list({ sort: "created_at" });
  return (
    <>
      <h1 className="text-2xl font-semibold">Todos</h1>
      <Todos first={first.items} />
    </>
  );
}
