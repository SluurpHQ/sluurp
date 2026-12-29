import { said } from "./deep-mid.ts";
import { Count } from "./count.tsx";

/** A plain module two imports away, edited. */
export function Deep() {
  return <><span data-v>{said()}</span><Count /></>;
}
