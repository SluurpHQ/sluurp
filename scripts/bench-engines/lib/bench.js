// The same work in every runtime: each case timed three times, the fastest kept (ms).
const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());
let seed = 42;
const rand = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);

const cases = {
  // Pure computation: function calls and arithmetic.
  "fib(25)": () => { const fib = (n) => (n < 2 ? n : fib(n - 1) + fib(n - 2)); return fib(25); },
  // What most server code does: data in, JSON out.
  "JSON 5k records": () => {
    const rows = Array.from({ length: 5000 }, (_, i) => ({ id: `r${i}`, name: `Pupil ${i}`, marks: [i % 10, (i * 7) % 10, (i * 3) % 10], active: i % 2 === 0 }));
    let n = 0;
    for (let k = 0; k < 5; k++) n += JSON.parse(JSON.stringify(rows)).length;
    return n;
  },
  "sort 100k numbers": () => { seed = 42; const a = Array.from({ length: 100000 }, rand); a.sort((x, y) => x - y); return a[0]; },
  "strings and regex": () => {
    const parts = [];
    for (let i = 0; i < 50000; i++) parts.push(`item-${i}:${(i * 31) % 97}`);
    return parts.join(",").replace(/item-(\d+)/g, "x$1").split(",").length;
  },
  // A typical function body: filter, group and sum a page of records.
  "records: filter, group, sum": () => {
    const rows = Array.from({ length: 2000 }, (_, i) => ({ class: `c${i % 12}`, value: (i * 13) % 20, present: i % 5 !== 0 }));
    let total = 0;
    for (let k = 0; k < 50; k++) {
      const by = {};
      for (const r of rows) if (r.present) (by[r.class] ??= []).push(r.value);
      for (const v of Object.values(by)) total += v.reduce((a, b) => a + b, 0) / v.length;
    }
    return total;
  },
};

export function run() {
  const out = {};
  for (const [name, f] of Object.entries(cases)) {
    let best = Infinity;
    for (let i = 0; i < 3; i++) {
      const t = now();
      f();
      best = Math.min(best, now() - t);
    }
    out[name] = Math.round(best * 10) / 10;
  }
  return out;
}
