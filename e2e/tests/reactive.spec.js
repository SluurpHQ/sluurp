import { expect, test } from "@playwright/test";
import {
  action, collect, computed, discover, effect, flush, NotReady, onCleanup, optimistic,
  projection, sameItems, signal, store, untrack,
} from "../../client/sluurp-reactive.js";

/**
 * `@sluurp/twist/signals` on its own, in Node: what signals, computeds and effects promise, as the
 * TC39 proposal, Solid and Vue all describe it. A computed is always current when read; an effect
 * runs once per batch of writes, after what it reads is up to date; nothing runs that nobody reads.
 */

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test.describe("signals", () => {
  test("read by calling, written with set and update, unchanged writes cost nothing", async () => {
    const n = signal(1);
    let runs = 0;
    effect(() => (n(), runs++));
    n.set(1);
    n.update((v) => v + 1);
    await tick();
    expect(n()).toBe(2);
    expect(n.peek()).toBe(2);
    expect(runs).toBe(2);
    n.set(NaN);
    await tick();
    n.set(NaN);
    await tick();
    expect(runs).toBe(3);
  });

  test("writes are batched: three writes, one run", async () => {
    const a = signal(0);
    const b = signal(0);
    let runs = 0;
    effect(() => (a(), b(), runs++));
    a.set(1);
    b.set(1);
    a.set(2);
    await tick();
    expect(runs).toBe(2);
  });

  test("flush runs what is queued now", () => {
    const a = signal(0);
    let seen;
    effect(() => (seen = a()));
    a.set(3);
    flush();
    expect(seen).toBe(3);
  });

  test("untrack reads without depending", async () => {
    const a = signal(0);
    const b = signal(0);
    let runs = 0;
    effect(() => (a(), untrack(() => b()), runs++));
    b.set(1);
    await tick();
    expect(runs).toBe(1);
  });
});

test.describe("computeds", () => {
  test("are current when read, right after a write", () => {
    const a = signal(1);
    const double = computed(() => a() * 2);
    a.set(5);
    expect(double()).toBe(10);
  });

  test("work only when read, and only once per change", () => {
    const a = signal(1);
    let runs = 0;
    const double = computed(() => (runs++, a() * 2));
    a.set(2);
    a.set(3);
    expect(runs).toBeLessThanOrEqual(1);
    expect(double()).toBe(6);
    expect(double()).toBe(6);
    const before = runs;
    expect(double()).toBe(6);
    expect(runs).toBe(before);
  });

  test("a computed nobody reads does no work when its sources change", async () => {
    const a = signal(1);
    let runs = 0;
    computed(() => (runs++, a()));
    const was = runs;
    a.set(2);
    a.set(3);
    await tick();
    expect(runs).toBe(was);
  });

  test("equals keeps the old value, and readers do not run again", async () => {
    const list = signal([1, 2]);
    const same = computed(() => list().slice(), { equals: sameItems });
    let runs = 0;
    effect(() => (same(), runs++));
    const first = same();
    list.set([1, 2]);
    await tick();
    expect(same()).toBe(first);
    expect(runs).toBe(1);
  });

  test("chains stay current", () => {
    const a = signal(1);
    const b = computed(() => a() + 1);
    const c = computed(() => b() * 10);
    a.set(4);
    expect(c()).toBe(50);
  });

  test("a branch no longer read is no longer a dependency", async () => {
    const which = signal(true);
    const a = signal(1);
    const b = signal(1);
    let runs = 0;
    const pick = computed(() => (runs++, which() ? a() : b()));
    effect(() => pick());
    which.set(false);
    await tick();
    const was = runs;
    a.set(2);
    await tick();
    expect(runs).toBe(was);
  });

  test("lazy is accepted, and waits to be read", () => {
    let runs = 0;
    const later = computed(() => (runs++, 1), { lazy: true });
    expect(runs).toBe(0);
    expect(later()).toBe(1);
    expect(runs).toBe(1);
  });

  test("a set value is what is read until a source changes", () => {
    const a = signal(1);
    const double = computed(() => a() * 2);
    expect(double()).toBe(2);
    double.set(99);
    expect(double()).toBe(99);
    a.set(3);
    expect(double()).toBe(6);
  });
});

test.describe("effects", () => {
  test("glitch-free: an effect never sees a new source beside an old computed, and runs once", async () => {
    const a = signal(1);
    const holder = signal(null);
    const seen = [];
    effect(() => {
      const c = holder();
      if (c) seen.push(`${a()} -> ${c()}`);
    });
    holder.set(computed(() => a() * 10));
    await tick();
    seen.length = 0;
    a.set(2);
    await tick();
    expect(seen).toEqual(["2 -> 20"]);
  });

  test("a diamond runs its effect once per write", async () => {
    const a = signal(1);
    const b = computed(() => a() + 1);
    const c = computed(() => a() * 2);
    const seen = [];
    effect(() => seen.push([b(), c()]));
    a.set(2);
    await tick();
    expect(seen).toEqual([[2, 2], [3, 4]]);
  });

  test("effects run in the order they were made", async () => {
    const a = signal(0);
    const order = [];
    effect(() => (a(), order.push("first")));
    effect(() => (a(), order.push("second")));
    order.length = 0;
    a.set(1);
    await tick();
    expect(order).toEqual(["first", "second"]);
  });

  test("one effect throwing does not stop the others", async () => {
    const a = signal(1);
    let after = 0;
    const errors = [];
    const report = globalThis.reportError;
    globalThis.reportError = (e) => errors.push(e);
    try {
      effect(() => {
        if (a() === 2) throw new Error("boom");
      });
      effect(() => (a(), after++));
      a.set(2);
      await tick();
      expect(after).toBe(2);
      expect(errors.map((e) => e.message)).toEqual(["boom"]);
    } finally {
      globalThis.reportError = report;
    }
  });

  test("a disposed effect never runs again, even when disposed in the same batch", async () => {
    const show = signal(true);
    const value = signal(1);
    let runs = 0;
    let disposeRow;
    effect(() => {
      if (!show() && disposeRow) disposeRow();
    });
    disposeRow = effect(() => (value(), runs++));
    runs = 0;
    show.set(false);
    value.set(2);
    await tick();
    value.set(3);
    await tick();
    expect(runs).toBe(0);
  });

  test("an effect that writes what it reads settles, it does not loop", async () => {
    const n = signal(0);
    let runs = 0;
    effect(() => {
      runs++;
      if (n() < 3) n.set(n() + 1);
    });
    await tick();
    await tick();
    expect(n()).toBe(3);
    expect(runs).toBeLessThan(10);
  });

  test("split form: compute is tracked, apply is not, and gets the previous value", async () => {
    const a = signal(1);
    const other = signal(0);
    const calls = [];
    effect(() => a(), (now, before) => {
      calls.push([now, before]);
      other();
    });
    a.set(2);
    await tick();
    other.set(1);
    await tick();
    expect(calls).toEqual([[1, undefined], [2, 1]]);
  });

  test("owns: what a run makes ends with the next run", async () => {
    const a = signal(0);
    const inner = signal(0);
    let innerRuns = 0;
    effect(() => {
      a();
      effect(() => (inner(), innerRuns++));
    }, { owns: true });
    a.set(1);
    await tick();
    innerRuns = 0;
    inner.set(1);
    await tick();
    expect(innerRuns).toBe(1);
  });

  test("collect gathers what is made, and its disposer ends it all, cleanups too", async () => {
    const a = signal(0);
    let runs = 0;
    let cleaned = 0;
    const [value, dispose] = collect(() => {
      effect(() => (a(), runs++));
      onCleanup(() => cleaned++);
      return "built";
    });
    expect(value).toBe("built");
    dispose();
    a.set(1);
    await tick();
    expect(runs).toBe(1);
    expect(cleaned).toBe(1);
  });

  test("a computed made inside an owner ends with it", async () => {
    const a = signal(0);
    let runs = 0;
    const [c, dispose] = collect(() => computed(() => (runs++, a())));
    effect(() => c());
    dispose();
    const was = runs;
    a.set(1);
    await tick();
    expect(runs).toBe(was);
  });

  test("reading a signal many times keeps one subscription", async () => {
    const a = signal(0);
    let runs = 0;
    effect(() => {
      for (let i = 0; i < 1000; i++) a();
      runs++;
    });
    a.set(1);
    await tick();
    expect(runs).toBe(2);
  });
});

test.describe("async computeds", () => {
  test("keep the last answer while the next comes, and say pending, error and ready", async () => {
    const id = signal(1);
    let fail = false;
    const user = computed(() => {
      const n = id();
      return new Promise((resolve, reject) => setTimeout(() => (fail ? reject(new Error("gone")) : resolve(`user ${n}`)), 5));
    });
    expect(user.ready()).toBe(false);
    expect(user()).toBe(undefined);
    await new Promise((r) => setTimeout(r, 20));
    expect(user()).toBe("user 1");
    expect(user.ready()).toBe(true);
    id.set(2);
    flush();
    expect(user.pending()).toBe(true);
    expect(user()).toBe("user 1");
    await new Promise((r) => setTimeout(r, 20));
    expect(user()).toBe("user 2");
    expect(user.pending()).toBe(false);
    fail = true;
    user.refresh();
    await new Promise((r) => setTimeout(r, 20));
    expect(user.error()?.message).toBe("gone");
    expect(user()).toBe("user 2");
  });

  test("an answer overtaken by a newer question is dropped", async () => {
    const q = signal("slow");
    const answer = computed(() => {
      const asked = q();
      return new Promise((r) => setTimeout(() => r(asked), asked === "slow" ? 30 : 5));
    });
    answer();
    q.set("fast");
    flush();
    await new Promise((r) => setTimeout(r, 50));
    expect(answer()).toBe("fast");
  });

  test("effects reading one run again when its answer comes", async () => {
    const answer = computed(() => new Promise((r) => setTimeout(() => r(42), 5)));
    const seen = [];
    effect(() => seen.push(answer()));
    await new Promise((r) => setTimeout(r, 20));
    expect(seen).toEqual([undefined, 42]);
  });

  test("discover: an unanswered computed read while building throws NotReady to the boundary", async () => {
    const answer = computed(() => new Promise((r) => setTimeout(() => r("here"), 5)));
    const first = discover(() => `got ${answer()}`);
    expect(first.ready).toBe(false);
    expect(first.sources.length).toBe(1);
    await new Promise((r) => setTimeout(r, 20));
    const second = discover(() => `got ${answer()}`);
    expect(second).toMatchObject({ ready: true, value: "got here" });
    expect(new NotReady(answer)).toBeInstanceOf(Error);
  });
});

test.describe("optimistic and action", () => {
  test("a guess shows at once and goes when the change fails", async () => {
    const list = signal(["a"]);
    const shown = optimistic(list);
    const failing = shown.apply((l) => [...l, "b"], Promise.reject(new Error("no")));
    expect(shown()).toEqual(["a", "b"]);
    await failing.catch(() => {});
    await tick();
    expect(shown()).toEqual(["a"]);
  });

  test("action says pending, its error and its result", async () => {
    const save = action(async (x) => {
      if (x === "bad") throw new Error("refused");
      return x * 2;
    });
    const going = save(2);
    expect(save.pending()).toBe(true);
    expect(await going).toBe(4);
    expect(save.pending()).toBe(false);
    expect(save.result()).toBe(4);
    await save("bad").catch(() => {});
    expect(save.error()?.message).toBe("refused");
  });
});

test.describe("stores", () => {
  test("track each property on its own", async () => {
    const [state, setState] = store({ todos: [{ title: "milk", done: false }, { title: "eggs", done: false }] });
    let doneRuns = 0;
    let titleRuns = 0;
    effect(() => (state.todos[0].done, doneRuns++));
    effect(() => (state.todos[1].title, titleRuns++));
    setState((d) => {
      d.todos[0].done = true;
    });
    await tick();
    expect(state.todos[0].done).toBe(true);
    expect(doneRuns).toBe(2);
    expect(titleRuns).toBe(1);
  });

  test("arrays: push wakes length and iteration", async () => {
    const [state, setState] = store({ list: [] });
    const seen = [];
    effect(() => seen.push(state.list.map((x) => x).join(",")));
    setState((d) => {
      d.list.push("a");
    });
    await tick();
    setState({ list: ["x", "y"] });
    await tick();
    expect(seen).toEqual(["", "a", "x,y"]);
  });

  test("are changed only through the setter", () => {
    const [state] = store({ a: 1 });
    expect(() => {
      state.a = 2;
    }).toThrow();
  });

  test("projection: a store derived from signals", async () => {
    const chosen = signal(1);
    const names = { 1: "one", 2: "two" };
    const selected = projection((d) => {
      d.id = chosen();
      d.name = names[chosen()];
    }, {});
    chosen.set(2);
    await tick();
    expect(selected.name).toBe("two");
  });
});
