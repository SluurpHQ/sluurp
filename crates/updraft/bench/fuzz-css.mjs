// Random stylesheets for the compiler: pieces of user CSS (nesting, @apply, @variant, @media, @layer, @utility,
// @custom-variant, @theme options, CSS functions) put together at random, with classes from Tailwind's class list.
//   node fuzz-css.mjs [cases=200] [seed=1]
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { compile, optimize, __unstable__loadDesignSystem } from "@tailwindcss/node";

const here = dirname(fileURLToPath(import.meta.url));
const [count = 200, seed0 = 1] = process.argv.slice(2).map(Number);
let seed = seed0;
const rand = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
const pick = (xs) => xs[Math.floor(rand() * xs.length)];
const some = (xs, n) => Array.from({ length: n }, () => pick(xs));

const ds = await __unstable__loadDesignSystem('@import "tailwindcss";', { base: here });
const classes = ds.getClassList().map(([c]) => c).filter((c) => !c.startsWith("-") || rand() < 0.3);
const simpleVariants = ["hover", "focus", "md", "lg", "dark", "group-hover", "peer-checked", "first", "last", "odd", "disabled", "aria-expanded", "data-open", "supports-grid", "motion-safe", "print", "max-sm", "@md", "not-first", "has-focus", "in-open", "before", "after", "placeholder", "file", "marker", "*", "starting", "rtl", "open"];
const cls = () => (rand() < 0.4 ? `${pick(simpleVariants)}:${pick(classes)}` : pick(classes));
const apply = () => `@apply ${some(classes, 1 + Math.floor(rand() * 3)).join(" ")} ${rand() < 0.5 ? cls() : ""};`;
const selectors = [".card", ".btn", "a", ".x .y", ".a, .b", "ul > li", "#id", "[data-x]", ":root", "input:focus", ".parent", "main article"];
const nested = ["&:hover", "& .child", ".inner &", "&.active", "& + &", "&::before", "> p", "&:not(.x)", ":where(&) span", "& a, & button", "@media (width >= 40rem)", "@supports (display: grid)", "@container (width > 20rem)", "&:is(.a, .b)", "*:hover &", "&[aria-current]"];
const decls = ["color: red;", "padding: --spacing(3);", "margin: calc(var(--spacing) * -2);", "background: --alpha(var(--color-blue-500) / 25%);", "border-color: --theme(--color-gray-200, #eee);", "font-family: --theme(--font-mono);", "--local: 1px;", "width: theme(--breakpoint-md);", "color: var(--color-red-500);", "transition: all var(--default-transition-duration);", "animation: var(--animate-spin);", "inset: 0 !important;", "box-shadow: var(--shadow-lg);", "content: 'x';"];

function block(depth) {
  const parts = [];
  for (let i = 0, n = 1 + Math.floor(rand() * 3); i < n; i++) {
    const r = rand();
    if (r < 0.35) parts.push(apply());
    else if (r < 0.7) parts.push(pick(decls));
    else if (depth < 2) {
      const sel = pick(nested);
      parts.push(`${sel} { ${block(depth + 1)} }`);
    } else parts.push(pick(decls));
  }
  if (depth === 0 && rand() < 0.2) parts.push(`@variant ${pick(["hover", "dark", "md", "focus-visible", "group-hover"])} { ${pick(decls)} }`);
  return parts.join(" ");
}

const pieces = [
  () => `${pick(selectors)} { ${block(0)} }`,
  () => `@layer components { ${pick(selectors)} { ${block(0)} } }`,
  () => `@layer base { ${pick(["h1", "body", "*", "button"])} { ${block(1)} } }`,
  () => `@media (prefers-color-scheme: dark) { ${pick(selectors)} { ${block(1)} } }`,
  () => `@theme { --color-${pick(["brand", "accent", "ink"])}: ${pick(["#0af", "oklch(70% 0.1 200)", "rgb(10 20 30)"])}; --spacing-${pick(["13", "huge", "1\\.5"])}: ${pick(["3.25rem", "11px"])}; }`,
  () => `@theme ${pick(["inline", "static", "reference", "default", "inline reference"])} { --color-${pick(["mist", "fog"])}: ${pick(["var(--x)", "#abcdef"])}; --radius-${pick(["blob", "pill"])}: 2rem; }`,
  () => `@theme { --animate-${pick(["float", "fade"])}: float 3s ease infinite; @keyframes float { 0%, 100% { transform: translateY(0) } 50% { transform: translateY(-4px) } } }`,
  () => `@utility ${pick(["tab", "fluid", "stack"])}-* { ${pick(["tab-size", "--n", "gap"])}: --value(integer, [integer]); ${rand() < 0.5 ? "opacity: --modifier(integer);" : ""} }`,
  () => `@utility ${pick(["center", "full-bleed", "no-scrollbar"])} { ${pick(decls)} ${rand() < 0.4 ? "&:hover { color: blue; }" : ""} }`,
  () => `@custom-variant ${pick(["hocus", "aria-busy2", "wide"])} ${pick(["(&:hover, &:focus)", "(@media (width >= 90rem))", "(&:where(.theme-x *))"])};`,
  () => `@custom-variant ${pick(["any-hover", "dark2"])} { @media (any-hover: hover) { &:hover { @slot; } } }`,
  () => `@source inline("${some(classes, 3).join(" ")} {hover:,focus:}${pick(classes)}");`,
  () => `@property --angle { syntax: '<angle>'; inherits: false; initial-value: 0deg; }`,
  () => `@font-face { font-family: X; src: url(x.woff2); }`,
  () => `@keyframes pulse2 { from { opacity: 1 } to { opacity: 0.5 } }`,
  () => `/* comment */ .z { ${pick(decls)} } /*! keep me */`,
  () => `@supports (color: oklch(0 0 0)) { .s { ${apply()} } }`,
];

const out = [];
for (let i = 0; i < count; i++) {
  const head = pick(['@import "tailwindcss";', '@import "tailwindcss" important;', '@import "tailwindcss/theme.css" layer(theme);\n@import "tailwindcss/utilities.css" layer(utilities);\n@import "tailwindcss/preflight.css" layer(base);']);
  const body = Array.from({ length: 2 + Math.floor(rand() * 6) }, () => pick(pieces)()).join("\n");
  const input = `${head}\n${body}\n`;
  const candidates = [...new Set(Array.from({ length: 20 }, cls))];
  let expected;
  try {
    const compiler = await compile(input, { base: here, onDependency: () => {} });
    const css = compiler.build(candidates);
    expected = { css, optimized: optimize(css, { minify: false }).code, minified: optimize(css, { minify: true }).code };
  } catch (e) {
    expected = { error: String(e.message ?? e) };
  }
  out.push({ name: `fuzz-css ${seed0}:${i}`, input, candidates, expected });
}
mkdirSync(join(here, "out"), { recursive: true });
writeFileSync(join(here, "out", "cases.json"), JSON.stringify(out));
console.log(`${out.length} random stylesheets written to out/cases.json (${out.filter((c) => c.expected.error).length} errors)`);
