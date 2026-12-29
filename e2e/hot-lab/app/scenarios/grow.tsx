import { Count } from "./count.tsx";

/** Made to import a file added, then let go of it. */
export function Grow() {
  return <><span data-v>{"v:1"}</span><Count /></>;
}
