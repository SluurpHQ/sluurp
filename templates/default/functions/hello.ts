// GET /api/fn/hello?name=Ada. Who may call it: anyone (a rule as collections have them; none, superusers only).
export const rule = "";

export default async function (ctx: { query: Record<string, string>; collection: (name: string) => { count(): Promise<number> } }) {
  return { hello: ctx.query.name ?? "world", todos: await ctx.collection("todos").count() };
}
