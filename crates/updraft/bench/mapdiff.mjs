// Where two inline source maps part: `node mapdiff.mjs out/<name>.tailwind.css out/<name>.updraft.css`.
import { readFileSync } from "node:fs";

const read = (f) => {
  const css = readFileSync(f, "utf8");
  const m = css.match(/sourceMappingURL=data:application\/json;base64,([^ ]+) \*\//);
  return JSON.parse(Buffer.from(m[1], "base64").toString("utf8"));
};
const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
function decode(mappings) {
  const out = [];
  let line = 0, src = 0, ol = 0, oc = 0;
  for (const l of mappings.split(";")) {
    line++;
    let col = 0;
    for (const seg of l.split(",")) {
      if (!seg) continue;
      const vals = [];
      let v = 0, shift = 0;
      for (const c of seg) {
        const d = chars.indexOf(c);
        v += (d & 31) << shift;
        if (d & 32) shift += 5;
        else { vals.push(v & 1 ? -(v >> 1) : v >> 1); v = 0; shift = 0; }
      }
      col += vals[0];
      if (vals.length > 1) { src += vals[1]; ol += vals[2]; oc += vals[3]; }
      out.push(`${line}:${col} -> ${src} ${ol + 1}:${oc}`);
    }
  }
  return out;
}
const [a, b] = process.argv.slice(2).map(read);
console.log("sources", JSON.stringify(a.sources) === JSON.stringify(b.sources) ? "same" : `\n  tw ${a.sources}\n  up ${b.sources}`);
console.log("contents", JSON.stringify(a.sourcesContent) === JSON.stringify(b.sourcesContent) ? "same" : "DIFFERENT");
console.log("keys", Object.keys(a).join(","), "|", Object.keys(b).join(","));
const [x, y] = [decode(a.mappings), decode(b.mappings)];
let i = 0;
while (i < x.length && i < y.length && x[i] === y[i]) i++;
console.log(`mappings: ${x.length} vs ${y.length}, first difference at ${i}`);
for (let j = Math.max(0, i - 3); j < i + 8; j++) console.log(`  ${(x[j] ?? "").padEnd(24)} ${y[j] ?? ""}`);
