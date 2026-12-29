import type { ReactNode } from "react"

const stripes = (colours: string[], across = false) => (
  <svg viewBox="0 0 3 3" preserveAspectRatio="none" aria-hidden="true">
    {colours.map((fill, i) => (across ? <rect key={i} y={i} width="3" height="1" fill={fill} /> : <rect key={i} x={i} width="1" height="3" fill={fill} />))}
  </svg>
)

/** Flags for the languages the kit speaks, by language code, drawn to fill a square. */
export const FLAGS: Record<string, () => ReactNode> = {
  en: () => (
    <svg viewBox="0 0 60 60" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <rect width="60" height="60" fill="#012169" />
      <path d="M0 0l60 60M60 0L0 60" stroke="#fff" strokeWidth="12" />
      <path d="M0 0l60 60M60 0L0 60" stroke="#C8102E" strokeWidth="4" />
      <path d="M30 0v60M0 30h60" stroke="#fff" strokeWidth="20" />
      <path d="M30 0v60M0 30h60" stroke="#C8102E" strokeWidth="12" />
    </svg>
  ),
  fr: () => stripes(["#0055A4", "#fff", "#EF4135"]),
  ro: () => stripes(["#002B7F", "#FCD116", "#CE1126"]),
  it: () => stripes(["#009246", "#fff", "#CE2B37"]),
  be: () => stripes(["#000", "#FDDA24", "#EF3340"]),
  ie: () => stripes(["#169B62", "#fff", "#FF883E"]),
  de: () => stripes(["#000", "#DD0000", "#FFCE00"], true),
  nl: () => stripes(["#AE1C28", "#fff", "#21468B"], true),
  ru: () => stripes(["#fff", "#0039A6", "#D52B1E"], true),
  hu: () => stripes(["#CE2939", "#fff", "#477050"], true),
  bg: () => stripes(["#fff", "#00966E", "#D62612"], true),
  es: () => (
    <svg viewBox="0 0 3 4" preserveAspectRatio="none" aria-hidden="true">
      <rect width="3" height="4" fill="#AA151B" />
      <rect y="1" width="3" height="2" fill="#F1BF00" />
    </svg>
  ),
  pl: () => stripes(["#fff", "#DC143C"], true),
  uk: () => stripes(["#0057B7", "#FFD700"], true),
}

/** The flag for a language code (`fr`, `en-GB`), or nothing when the kit has none. */
export const flagOf = (code: string): ReactNode => FLAGS[code.toLowerCase().split(/[-_]/)[0]!]?.() ?? null
