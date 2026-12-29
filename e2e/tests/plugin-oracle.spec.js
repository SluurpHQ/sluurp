import { test, expect } from "@playwright/test";
import { boot } from "../support/server.js";
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { homedir } from "node:os";

// Needs Oracle Free in Docker:
// docker run -d --name sluurp-oracle -p 1521:1521 -e ORACLE_PASSWORD=sluurp-test -e APP_USER=sluurp -e APP_USER_PASSWORD=sluurp-test gvenzl/oracle-free:slim-faststart
const BIN = join(homedir(), "dev/sluurp-plugins/oracle/bin/windows-x86_64/oracle.exe");
const URL = process.env.ORACLE_URL ?? "oracle://sluurp:sluurp-test@localhost:1521/FREEPDB1";

test("the oracle plugin: queries, exact numbers and dates, transactions", async ({ request }) => {
  test.skip(!existsSync(BIN), "the oracle plugin is not built here");
  process.env.SLUURP_NATIVE_PLUGINS = "oracle";
  process.env.ORACLE_URL = URL;
  const app = await boot({
    files: {
      "plugins/oracle/bin/windows-x86_64/oracle.exe": readFileSync(BIN),
      "plugins/oracle/plugin.json": JSON.stringify({ name: "oracle", version: "1.0.0", run: "bin/{platform}/oracle" }),
      "index.html": "<p>oracle</p>",
      "functions/orders.ts": `import oracle from "plugin:oracle";
export const rule = "";
export default async () => {
  await oracle.execute("begin execute immediate 'drop table orders'; exception when others then null; end;");
  await oracle.execute("create table orders (id number(20) primary key, total number(12,2), placed date)");
  await oracle.execute("insert into orders values (:1, :2, :3)", [12345678901234567n, "19.99", new Date("2026-10-01T12:00:00Z")]);
  await oracle.transaction(async (tx) => {
    await tx.execute("insert into orders values (2, 5.50, sysdate)");
  });
  await oracle.transaction(async (tx) => {
    await tx.execute("insert into orders values (3, 1, sysdate)");
    throw new Error("no");
  }).catch(() => {});
  const rows = await oracle.query("select id, total, placed from orders order by id");
  return rows.map((r) => ({ id: typeof r.id + ":" + r.id, total: r.total, placed: r.placed instanceof Date }));
};`,
    },
  });
  try {
    const res = await request.get(app.url + "/api/fn/orders");
    const body = await res.json();
    expect(res.status(), JSON.stringify(body)).toBe(200);
    expect(body).toEqual([
      { id: "number:2", total: "5.5", placed: true },
      { id: "bigint:12345678901234567", total: "19.99", placed: true },
    ]);
  } finally {
    await app.stop();
  }
});
