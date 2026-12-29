// Packages Sluurp vendors from a CDN's ES module build, which comes without its types: what Sluurp's own
// code uses of each.

declare module "roughjs" {
  /** rough.js: shapes drawn as by hand. */
  const rough: { generator(): unknown };
  export default rough;
}

/** Liang's hyphenation patterns, one module per language. */
declare module "hyphen/*" {
  export function hyphenateSync(text: string, options?: { hyphenChar?: string; minWordLength?: number }): string;
  const patterns: { hyphenateSync: typeof hyphenateSync };
  export default patterns;
}
