// Tailwind's compiler on each case of data/tailwind-conformance.json (its own tests' inputs and candidates, and
// more from cases-extra.json), written to out/cases.json for `cargo run --release --example cases`, which
// compares updraft's output with these byte for byte.
//   node cases.mjs
import { mkdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { compile, optimize } from "@tailwindcss/node";

const here = dirname(fileURLToPath(import.meta.url));
const data = JSON.parse(readFileSync(join(here, "..", "data", "tailwind-conformance.json"), "utf8"));
// Many classes in one build: the sort across utilities and variants.
const every = [...new Set(data.cases.flatMap((c) => c.candidates))];
const variants = ["hover", "focus", "md", "lg", "dark", "group-hover", "peer-focus", "not-hover", "has-checked", "aria-checked", "data-open", "before", "after", "*", "max-md", "@md", "first", "odd", "supports-grid", "motion-safe", "print", "rtl", "starting", "open", "in-focus", "group-hover/item", "peer-[.x]", "[&_p]", "nth-3", "sm:hover", "md:dark", "hover:focus"];
const utilities = ["flex", "p-4", "bg-red-500/50", "text-sm", "underline", "shadow-md", "ring-2", "translate-x-4", "grid-cols-3", "rounded-lg", "font-bold", "opacity-50", "w-1/2", "space-x-2", "divide-y", "from-red-500", "blur-sm", "transition", "animate-spin", "border"];
const extra = [
  { name: "all conformance candidates, default theme", input: '@import "tailwindcss";', candidates: every },
  { name: "variants x utilities", input: '@import "tailwindcss";', candidates: variants.flatMap((v) => utilities.map((u) => `${v}:${u}`)) },
  { name: "all conformance candidates, utilities only", input: '@import "tailwindcss/theme.css" layer(theme);\n@import "tailwindcss/utilities.css" layer(utilities);', candidates: every },
  {
    name: "theme() dot paths",
    input: `@import "tailwindcss";
@theme { --color-brand: #f60; --spacing-18: 4.5rem; --text-huge: 5rem; --text-huge--line-height: 1.1; }
.a {
  color: theme(colors.red.500);
  background: theme(colors.red.500 / 50%);
  border-color: theme(colors.brand);
  margin: theme(spacing.4) theme(spacing[2.5]) theme(spacing.18);
  font-size: theme(fontSize.sm);
  line-height: theme(fontSize.sm[1].lineHeight, 1);
  font-family: theme(fontFamily.sans);
  border-radius: theme(borderRadius.lg) theme(borderRadius.DEFAULT);
  box-shadow: theme(boxShadow.md);
  transition-duration: theme(transitionDuration.DEFAULT);
  width: theme(maxWidth.prose) theme(maxWidth.xl);
  height: theme(height.screen);
  z-index: theme(zIndex.50);
  opacity: theme(opacity.75);
  font-weight: theme(fontWeight.semibold);
  letter-spacing: theme(letterSpacing.wide);
  outline-color: theme(colors.gray.950/20%);
  grid-template-columns: theme(gridTemplateColumns.3);
  text: theme(fontSize.huge) theme(fontSize.huge[1].lineHeight, x);
}
@media (width >= theme(screens.md)) { .b { color: theme('colors.blue.500') } }`,
    candidates: ["w-[theme(spacing.12)]", "text-[theme(colors.green.600)]", "p-[theme(spacing.px)]", "[--x:theme(screens.lg)]"],
  },
  ...(existsSync(join(here, "cases-extra.json")) ? JSON.parse(readFileSync(join(here, "cases-extra.json"), "utf8")) : []),
];
const all = [...data.cases.map((c, i) => ({ name: `${c.file} ${c.test} #${i}`, input: c.input ?? '@import "tailwindcss";', candidates: c.candidates })), ...extra];

const out = [];
for (const c of all) {
  let expected;
  try {
    const compiler = await compile(c.input, { base: here, onDependency: () => {} });
    const css = compiler.build(c.candidates);
    expected = { css, optimized: optimize(css, { minify: false }).code, minified: optimize(css, { minify: true }).code };
  } catch (e) {
    expected = { error: String(e.message ?? e) };
  }
  out.push({ ...c, expected });
}
mkdirSync(join(here, "out"), { recursive: true });
writeFileSync(join(here, "out", "cases.json"), JSON.stringify(out));
console.log(`${out.length} cases written to out/cases.json`);
