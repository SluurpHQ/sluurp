import { test, expect } from "@playwright/test";
import { binary, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import dgram from "node:dgram";
import net from "node:net";

// Three servers on this machine made into one cluster: joined with a token, voters promoted, a new
// leader when the leader dies, and the door shut to anyone without the cluster's certificate.
test("a swarm: init, join, failover", async () => {
  test.setTimeout(90000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const status = (n) => {
    const lines = cli(n, "cluster", "status").trim().split("\n");
    return { head: lines[0], nodes: lines.slice(1).map((l) => l.trim().split(/\s+/)) };
  };
  const servers = {};
  const serve = (n, ...more) => (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, ...more], { stdio: "ignore" }));
  const until = async (check) => expect.poll(() => { try { return check(); } catch { return false; } }, { timeout: 20000, intervals: [250] }).toBe(true);
  try {
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    serve(1, "--dns", `127.0.0.1:${port + 100}`);
    await until(() => status(1).nodes.some((n) => n[0] === "n1" && n[2] === "leader"));
    serve(2, "--join", token, "--cluster-addr", `127.0.0.1:${port + 2}`, "--node-id", "n2");
    serve(3, "--join", token, "--cluster-addr", `127.0.0.1:${port + 3}`, "--node-id", "n3");
    await until(() => status(1).nodes.filter((n) => n[2] === "voter").length === 2);

    // The nodes that take requests, as DNS for a load balancer in front: an SRV per node, its web port.
    // Over UDP, and over TCP as Caddy's resolvers ask (each message with its length before it).
    const srvPorts = async (overTcp = false) => {
      const name = Buffer.concat([..."_http._tcp.sluurp".split(".").map((l) => Buffer.concat([Buffer.from([l.length]), Buffer.from(l)])), Buffer.from([0])]);
      const query = Buffer.concat([Buffer.from([0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]), name, Buffer.from([0, 33, 0, 1])]);
      const srv = await new Promise((resolve, reject) => {
        if (overTcp) {
          const sock = net.connect(port + 100, "127.0.0.1", () => sock.write(Buffer.concat([Buffer.from([query.length >> 8, query.length & 255]), query])));
          let got = Buffer.alloc(0);
          sock.on("data", (d) => {
            got = Buffer.concat([got, d]);
            if (got.length >= 2 && got.length >= 2 + got.readUInt16BE(0)) { sock.end(); resolve(got.subarray(2)); }
          });
          sock.on("error", reject);
          return;
        }
        const sock = dgram.createSocket("udp4");
        sock.on("message", (msg) => { sock.close(); resolve(msg); });
        sock.on("error", reject);
        sock.send(query, port + 100, "127.0.0.1");
      });
      const ports = [];
      for (let at = srv.indexOf(Buffer.from([0, 33, 0, 1]), 12) + 4, i = 0; i < srv.readUInt16BE(6); i++) {
        at += 2 + 8; // the name (a pointer), type, class, time to live
        const len = srv.readUInt16BE(at);
        ports.push(srv.readUInt16BE(at + 2 + 4));
        at += 2 + len;
      }
      return ports.sort();
    };
    // Once each has said where it takes requests, and been seen.
    await expect.poll(srvPorts, { timeout: 20000, intervals: [500] }).toEqual([web + 1, web + 2, web + 3]);
    expect(await srvPorts(true)).toEqual([web + 1, web + 2, web + 3]);

    // No limit on nodes, licensed or not: a fourth joins as the others did.
    serve(4, "--join", token, "--cluster-addr", `127.0.0.1:${port + 4}`, "--node-id", "n4");
    await until(() => status(1).nodes.length === 4);

    servers[1].kill();
    await until(() => status(2).nodes.some((n) => (n[0] === "n2" || n[0] === "n3") && n[2] === "leader"));

    // Without the cluster's certificate: only the CA and the join door answer.
    const res = await fetch(`https://127.0.0.1:${port + 2}/swarm/status`).catch((e) => e);
    expect(res instanceof Error || res.status === 403).toBe(true);
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
});
