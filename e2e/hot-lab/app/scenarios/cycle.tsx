import { both } from "./cycle-a.ts";
import { back } from "./cycle-b.ts";
import { Count } from "./count.tsx";

/** Two modules importing each other: each edited. */
export function Cycle() {
  return <><span data-v>{both()}</span><Count /></>;
}

export function CycleNear() {
  return <><span data-v>{back()}</span><Count /></>;
}
