import { Count } from "./count.tsx";

/** Several elements, no wrapper. */
export function Several() {
  return <><span data-v>{"v:1"}</span><span>two</span><Count /></>;
}
