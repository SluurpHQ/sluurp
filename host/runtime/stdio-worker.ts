// One run of server code for a core started without the host (its tests: `functions::bun::use_process`), in a
// process of its own: the preludes and the job come in on stdin, a line each; each call into Sluurp goes out on
// stdout as `{"call":…}` and is answered by a line on stdin; the outcome goes out as `{"done":…}`.
import { readSync, writeSync } from "node:fs";

let buffered = "";
const chunk = Buffer.alloc(65536);
function line(): string {
  for (;;) {
    const at = buffered.indexOf("\n");
    if (at >= 0) {
      const out = buffered.slice(0, at);
      buffered = buffered.slice(at + 1);
      return out;
    }
    let n = 0;
    try {
      n = readSync(0, chunk, 0, chunk.length, null);
    } catch (e: any) {
      if (e?.code === "EAGAIN") continue;
      throw e;
    }
    if (n === 0) process.exit(0);
    buffered += chunk.toString("utf8", 0, n);
  }
}
const send = (message: unknown) => writeSync(1, JSON.stringify(message) + "\n");

const prelude = JSON.parse(line()) as string;
const job = JSON.parse(line());
(globalThis as any).__sluurpCore = {
  scriptPrelude: () => prelude,
  hostCall: (_token: number, request: string) => {
    send({ call: request });
    return JSON.parse(line()) as string;
  },
};
(globalThis as any).__sluurpBeat = () => send({ beat: true });
(globalThis as any).postMessage =(outcome: unknown) => {
  send({ done: outcome });
  process.exit(0);
};
await import("./script-worker.ts");
(globalThis as any).onmessage({ data: job });
