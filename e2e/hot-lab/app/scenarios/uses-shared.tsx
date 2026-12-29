import { WORD } from "./shared.ts";
import { Count } from "./count.tsx";

export function UsesShared() {
  return <><span data-v>{WORD}</span><Count /></>;
}
