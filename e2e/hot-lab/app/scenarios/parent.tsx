import { Child } from "./child.tsx";
import { Count } from "./count.tsx";

/** A child in another file, edited; the parent's state kept. */
export function Parent() {
  return <><Child /><Count /></>;
}
