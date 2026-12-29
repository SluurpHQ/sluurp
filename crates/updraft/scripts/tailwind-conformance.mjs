// Downloads Tailwind's utility and variant tests at a pinned commit and
// writes their cases to data/tailwind-conformance.json for the Rust harness
// (src/tailwind/conformance.rs). Run: node scripts/tailwind-conformance.mjs

import { writeFileSync, mkdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const COMMIT = 'fa81d697fe572a10ac150d18964a093a7a874081'
const FILES = ['utilities.test.ts', 'variants.test.ts', 'index.test.ts', 'important.test.ts', 'prefix.test.ts', 'css-functions.test.ts', 'compat/legacy-utilities.test.ts']
const BASE = `https://raw.githubusercontent.com/tailwindlabs/tailwindcss/${COMMIT}/packages/tailwindcss/src/`
const OUT = join(dirname(fileURLToPath(import.meta.url)), '..', 'data', 'tailwind-conformance.json')

// The end of a bracketed expression starting at `i` (an opening bracket),
// skipping strings, templates and comments.
function closing(src, i) {
  const open = '([{', close = ')]}'
  let depth = 0
  for (; i < src.length; i++) {
    const c = src[i]
    if (c === '/' && src[i + 1] === '/') i = src.indexOf('\n', i)
    else if (c === '/' && src[i + 1] === '*') i = src.indexOf('*/', i) + 1
    else if (c === "'" || c === '"') {
      for (i++; src[i] !== c; i++) if (src[i] === '\\') i++
    } else if (c === '`') {
      for (i++; src[i] !== '`'; i++) {
        if (src[i] === '\\') i++
        else if (src[i] === '$' && src[i + 1] === '{') i = closing(src, i + 1)
      }
    } else if (open.includes(c)) depth++
    else if (close.includes(c) && --depth === 0) return i
  }
  return -1
}

function dedent(text) {
  const lines = text.split('\n')
  const indent = Math.min(...lines.filter((l) => l.trim()).map((l) => l.match(/^ */)[0].length))
  return lines.map((l) => l.slice(indent)).join('\n').trim()
}

const css = String.raw

function cases(file, src) {
  const out = []
  const tests = [...src.matchAll(/^\s*test\((['"`])(.*?)\1/gm)].map((m) => [m.index, m[2]])
  const nameAt = (i) => tests.filter(([at]) => at < i).at(-1)?.[1] ?? '?'
  let skipped = 0
  for (const m of src.matchAll(/expect\(\s*await run\(/g)) {
    const runOpen = m.index + m[0].length - 1
    const runClose = closing(src, runOpen)
    const expectClose = closing(src, src.indexOf('(', m.index))
    // `let input = css`...`` earlier in the same test.
    const testStart = tests.filter(([at]) => at < m.index).at(-1)?.[0] ?? 0
    const lets = [...src.slice(testStart, m.index).matchAll(/let (\w+) = (css`)/g)].map((l) => {
      const at = testStart + l.index + l[0].length - 1
      return `const ${l[1]} = ${src.slice(at - 3, src.indexOf('`', at + 1) + 1)};`
    })
    let args
    try {
      args = new Function('css', `${lets.join('\n')} return [${src.slice(runOpen + 1, runClose)}]`)(css)
    } catch {
      skipped++
      continue
    }
    const [candidates, input = null, options] = args
    if (!Array.isArray(candidates) || options) {
      skipped++
      continue
    }
    const rest = src.slice(expectClose + 1)
    let expected
    const snap = rest.match(/^\s*\.toMatchInlineSnapshot\(\s*`/)
    if (snap) {
      const start = expectClose + 1 + snap[0].length - 1
      const end = closing(src, start - 1)
      const literal = src.slice(start, src.lastIndexOf('`', end) + 1)
      try {
        expected = dedent(new Function(`return ${literal}`)()).replace(/^"|"$/g, '').trim()
      } catch {
        // A snapshot this reader cannot take apart: left out, and counted.
        skipped++
        continue
      }
    } else if (/^\s*\.toEqual\(\s*(''|"")\s*,?\s*\)/.test(rest)) expected = ''
    else {
      skipped++; if (process.env.WHY) console.log(nameAt(m.index), JSON.stringify(src.slice(expectClose+1, expectClose+50)))
      continue
    }
    out.push({ file, test: nameAt(m.index), candidates, input: input?.trim() ?? null, expected })
  }
  console.log(`${file}: ${out.length} cases, ${skipped} skipped`)
  return out
}

const all = []
for (const file of FILES) {
  const res = await fetch(BASE + file)
  if (!res.ok) throw new Error(`${file}: ${res.status}`)
  all.push(...cases(file, await res.text()))
}

mkdirSync(dirname(OUT), { recursive: true })
writeFileSync(
  OUT,
  JSON.stringify(
    {
      source: `https://github.com/tailwindlabs/tailwindcss/tree/${COMMIT}/packages/tailwindcss/src`,
      commit: COMMIT,
      license:
        'Test cases derived from Tailwind CSS, MIT License, Copyright (c) Tailwind Labs, Inc. https://github.com/tailwindlabs/tailwindcss/blob/main/LICENSE',
      cases: all,
    },
    null,
    1,
  ) + '\n',
)
console.log(`wrote ${all.length} cases to ${OUT}`)
