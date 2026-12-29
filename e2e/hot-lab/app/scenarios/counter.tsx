import { useState } from "react";

/** A component with its own state, edited. */
export function Counter() {
  const [n, setN] = useState(0);
  const [typed, setTyped] = useState("");
  return (
    <div>
      <span data-v>{"v:1"}</span>
      <button data-bump onClick={() => setN(n + 1)}>+</button> <span data-count>{n}</span>
      <input placeholder="Type" value={typed} onChange={(e) => setTyped(e.target.value)} />
    </div>
  );
}
