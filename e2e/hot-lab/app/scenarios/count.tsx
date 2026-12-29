import { useState } from "react";

/** State kept across edits: a reload or a lost copy shows as a count back at zero. */
export function Count() {
  const [n, setN] = useState(0);
  return <><button data-bump onClick={() => setN(n + 1)}>+</button> <span data-count>{n}</span></>;
}
