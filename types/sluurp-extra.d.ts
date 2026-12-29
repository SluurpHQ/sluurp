/** What a module is given beside its imports: `import.meta.env`, `import.meta.glob`, and files imported as text, address or CSS module. */


/**
 * Every file of the app matching a pattern, as Vite has it; expanded by the
 * server as the module is served (`src/glob.rs`). Keys are paths as the
 * pattern was written; values import the file when called, or are the
 * module itself (or one export of it, with `import`) when `eager`.
 */
interface ImportMeta {
  /** `MODE`, `DEV`, `PROD`, and the `PUBLIC_` values of the app's `.env` files. */
  readonly env: ImportMetaEnv;
  glob<T = Record<string, unknown>>(pattern: string | string[], options: { eager: true; import?: string }): Record<string, T>;
  glob<T = Record<string, unknown>>(pattern: string | string[], options?: { eager?: false; import?: string }): Record<string, () => Promise<T>>;
}

/** `import text from "./note.txt?raw"`: the file's text, as written. */
declare module "*?raw" {
  const text: string;
  export default text;
}

/** `import href from "./logo.svg?url"`: the file's address, changing with it. */
declare module "*?url" {
  const href: string;
  export default href;
}

/**
 * What `import.meta.env` holds (`src/env.rs`): only names starting `PUBLIC_`
 * are read from `.env`, `.env.development` / `.env.production` and the
 * server's environment, since whatever is here reaches every browser.
 */
interface ImportMetaEnv {
  readonly MODE: "development" | "production";
  readonly DEV: boolean;
  readonly PROD: boolean;
  readonly [key: `PUBLIC_${string}`]: string | undefined;
}

/** `import styles from "./card.module.css"`: each class, renamed to be the file's own. */
declare module "*.module.css" {
  const classes: Readonly<Record<string, string>>;
  export default classes;
}

/** `import "./sheet.css"`: the stylesheet, on the page. */
declare module "*.css";

/** `import face from "./serif.woff2"`, an image, a sound: the file's address, as the bundler gives it. */
declare module "*.woff2" {
  const href: string;
  export default href;
}
declare module "*.woff" {
  const href: string;
  export default href;
}
declare module "*.ttf" {
  const href: string;
  export default href;
}
declare module "*.otf" {
  const href: string;
  export default href;
}
declare module "*.png" {
  const href: string;
  export default href;
}
declare module "*.jpg" {
  const href: string;
  export default href;
}
declare module "*.webp" {
  const href: string;
  export default href;
}
declare module "*.mp3" {
  const href: string;
  export default href;
}

