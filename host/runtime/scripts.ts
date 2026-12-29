// Sluurp's server code on Bun: functions, hooks, jobs and views run in this process's JavaScript engine, each run in
// a worker of a pool. A worker runs one at a time, since a script's calls into Sluurp block its thread while the
// core answers; the pool grows when every worker is busy, so a run that starts another (a write firing a hook)
// never waits on itself. A run past its time is stopped by ending its worker.
type Job = { token: number; deadlineMs?: number; fresh?: boolean };
type Slot = { worker: Worker; busy: boolean; fail?: (why: string) => void };

/** Longest a run may take, waiting included: past it, its worker is ended and the run fails. */
const WALL = 60_000;
/** The worker's module: by the path it was built with in a compiled executable, else beside this file. */
const WORKER = /~BUN|%7EBUN|\$bunfs|%24bunfs/i.test(import.meta.url) ? "./runtime/script-worker.ts" : new URL("./script-worker.ts", import.meta.url).href;

export function useBunForScripts(core: any, addon: string, warm = 4) {
  const pool: Slot[] = [];
  const make = (): Slot => {
    const worker = new Worker(WORKER, { workerData: { addon } } as any);
    // A worker waiting for work keeps nothing alive.
    (worker as Worker & { unref(): void }).unref(); // Bun's Worker: the DOM's type has no unref
    const slot: Slot = { worker, busy: false };
    // A worker that fails outside a run (it could not start) is said, and replaced.
    worker.addEventListener("error", (e) => {
      console.error("sluurp: a script worker failed:", (e as ErrorEvent).message);
      slot.fail?.((e as ErrorEvent).message);
      if (pool.includes(slot)) pool.splice(pool.indexOf(slot), 1);
    });
    pool.push(slot);
    return slot;
  };
  const free = () => pool.find((s) => !s.busy) ?? make();
  // Warm, for a server: its first runs need not wait for a worker to start (a one-off command starts none it may not use).
  for (let i = 0; i < warm; i++) make();

  core.useScriptRunner(
    (text: string) =>
      new Promise<string>((resolve, reject) => {
        const job: Job = JSON.parse(text);
        // A run that must not leave anything behind (a probe sets globals) has a worker of its own, ended after.
        const slot = job.fresh ? make() : free();
        slot.busy = true;
        slot.fail = (why) => (done(), reject(new Error(why)));
        // Computing past its deadline, as the worker's beats stopping say: ended, as a wall is. Waiting does not count.
        let beaten = Date.now();
        const computing = setInterval(() => {
          if (Date.now() - beaten <= (job.deadlineMs ?? WALL)) return;
          stop(`computed for more than ${(job.deadlineMs ?? WALL) / 1000}s, and was stopped`);
        }, 250);
        const stop = (why: string) => {
          done();
          // Stopped where it was; a new worker takes its place.
          slot.worker.terminate();
          if (pool.includes(slot)) pool.splice(pool.indexOf(slot), 1);
          reject(new Error(why));
        };
        const done = () => {
          clearTimeout(timer);
          clearInterval(computing);
          slot.worker.removeEventListener("message", said);
          slot.busy = false;
          slot.fail = undefined;
          if (job.fresh) {
            slot.worker.terminate();
            if (pool.includes(slot)) pool.splice(pool.indexOf(slot), 1);
          }
        };
        const said = ({ data }: MessageEvent<{ ok: boolean; outcome?: string; error?: string; beat?: boolean }>) => {
          if (data.beat) return void (beaten = Date.now());
          done();
          if (data.ok) resolve(data.outcome ?? "null");
          else reject(new Error(data.error));
        };
        const timer = setTimeout(() => stop(`ran for more than ${WALL / 1000}s, and was stopped`), WALL);
        slot.worker.addEventListener("message", said);
        slot.worker.postMessage(job);
      }),
  );
}
