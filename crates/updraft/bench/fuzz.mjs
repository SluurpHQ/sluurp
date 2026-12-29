// Random cases for the compiler: classes from Tailwind's own class list (with modifiers, `!`, arbitrary values) under
// random variants (Tailwind's, arbitrary ones, custom ones), in random stylesheets; Tailwind's output written to
// out/cases.json for `cargo run --release --example cases`.
//   node fuzz.mjs [cases=200] [seed=1] [classes per case=40]
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { compile, optimize, __unstable__loadDesignSystem } from "@tailwindcss/node";

const here = dirname(fileURLToPath(import.meta.url));
const [count = 200, seed0 = 1, per = 40] = process.argv.slice(2).map(Number);
let seed = seed0;
const rand = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
const pick = (xs) => xs[Math.floor(rand() * xs.length)];

const ds = await __unstable__loadDesignSystem('@import "tailwindcss";', { base: here });
const classes = ds.getClassList();
const variants = ds.getVariants();
const arbitraryVariants = ["[&_p]", "[&:nth-child(3)]", "[@media(min-width:900px)]", "[@supports(display:grid)]", "[.dark_&]", "[&>*]", "group-[.is-open]", "peer-[:checked]", "has-[>img]", "not-[.x]", "in-[.y]", "data-[size=lg]", "aria-[sort=ascending]", "supports-[display:grid]", "min-[400px]", "max-[600px]", "@min-[400px]", "nth-[2n+1]", "group-hover/name", "peer-focus/x"];
const arbitraryUtilities = ["w-[13px]", "bg-[#abc]", "text-[length:var(--x)]", "[mask-type:alpha]", "grid-cols-[1fr_auto]", "shadow-[0_0_0_1px_red]", "bg-(--brand)", "p-(length:--gap)", "rotate-[17deg]", "-mt-[3px]", "text-[color:var(--c)]/50", "bg-red-500/[33%]", "content-['x']", "font-[650]", "leading-[1.3]", "ring-[3px]", "border-[2px_dashed]", "inset-[10%]", "translate-x-[calc(100%-1rem)]", "[--my-var:1px]"];
const stylesheets = [
  '@import "tailwindcss";',
  '@import "tailwindcss" important;',
  '@import "tailwindcss" prefix(tw);',
  '@import "tailwindcss/theme.css" layer(theme);\n@import "tailwindcss/utilities.css" layer(utilities);',
  '@import "tailwindcss";\n@theme { --color-brand: #f60; --breakpoint-xs: 30rem; --spacing: 0.3rem; }\n@custom-variant pointer-hover (@media (hover: hover) and (pointer: fine));\n@custom-variant theme-dark (&:where([data-theme=dark], [data-theme=dark] *));',
  '@import "tailwindcss";\n@theme inline { --color-surface: var(--surface); --font-body: var(--font-inter); }\n@utility glass { backdrop-filter: blur(8px); background: --alpha(var(--color-white) / 40%); }\n@utility gap-safe-* { gap: --value(--spacing-*, [length]); gap: calc(var(--spacing) * --value(integer)); }',
];

function variantString() {
  const v = pick(variants);
  if (v.values.length && rand() < 0.6) {
    const value = pick(v.values);
    return v.hasDash && v.name !== "@" ? `${v.name}-${value}` : `${v.name}${value}`;
  }
  if (v.isArbitrary && v.values.length === 0) return v.name;
  return v.name;
}

function candidate(prefix) {
  let base;
  const r = rand();
  if (r < 0.75) {
    const [name, meta] = pick(classes);
    base = name;
    if (meta.modifiers?.length && rand() < 0.3) base += `/${pick(meta.modifiers)}`;
  } else {
    base = pick(arbitraryUtilities);
  }
  if (rand() < 0.08) base = `${base}!`;
  const vs = [];
  const n = rand() < 0.5 ? 0 : rand() < 0.7 ? 1 : rand() < 0.8 ? 2 : 3;
  for (let i = 0; i < n; i++) vs.push(rand() < 0.8 ? variantString() : pick(arbitraryVariants));
  if (rand() < 0.1) vs.push(pick(["pointer-hover", "theme-dark"]));
  return [...(prefix ? [prefix] : []), ...vs, base].join(":");
}

const out = [];
for (let i = 0; i < count; i++) {
  const input = pick(stylesheets);
  const prefix = input.includes("prefix(tw)") ? "tw" : null;
  const candidates = [...new Set(Array.from({ length: per }, () => candidate(prefix)))];
  let expected;
  try {
    const compiler = await compile(input, { base: here, onDependency: () => {} });
    const css = compiler.build(candidates);
    expected = { css, optimized: optimize(css, { minify: false }).code, minified: optimize(css, { minify: true }).code };
  } catch (e) {
    expected = { error: String(e.message ?? e) };
  }
  out.push({ name: `fuzz ${seed0}:${i}`, input, candidates, expected });
}
mkdirSync(join(here, "out"), { recursive: true });
writeFileSync(join(here, "out", "cases.json"), JSON.stringify(out));
console.log(`${out.length} random cases written to out/cases.json`);
