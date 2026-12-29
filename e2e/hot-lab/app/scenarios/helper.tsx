import { Count } from "./count.tsx";

const label = () => "v:1";

/** A helper beside the component, edited. */
export function Helper() {
  return <><span data-v>{label()}</span><Count /></>;
}
