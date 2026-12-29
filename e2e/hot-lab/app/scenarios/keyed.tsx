import { Count } from "./count.tsx";

const ROWS = ["a", "b"];

/** Rows by key, each with its own state. */
export function Keyed() {
  return <><span data-v>{"v:1"}</span>{ROWS.map((r) => <span key={r}>{r} <Count /></span>)}</>;
}
