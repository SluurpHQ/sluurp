import { Counter } from "./scenarios/counter.tsx";
import { Helper } from "./scenarios/helper.tsx";
import { Several } from "./scenarios/list.tsx";
import { Parent } from "./scenarios/parent.tsx";
import { UsesShared } from "./scenarios/uses-shared.tsx";
import { Deep } from "./scenarios/deep.tsx";
import { Cycle, CycleNear } from "./scenarios/cycle.tsx";
import { JsonWords } from "./scenarios/json.tsx";
import { Grow } from "./scenarios/grow.tsx";
import { Keyed } from "./scenarios/keyed.tsx";
import { Styled } from "./scenarios/styled.tsx";
import { Count } from "./scenarios/count.tsx";

/** One card per kind of edit: the file whose marker it shows, and what it draws. */
const SCENARIOS = [
  { file: "scenarios/counter.tsx", draw: <Counter /> },
  { file: "scenarios/helper.tsx", draw: <Helper /> },
  { file: "scenarios/list.tsx", draw: <Several /> },
  { file: "scenarios/child.tsx", draw: <Parent /> },
  { file: "scenarios/shared.ts", draw: <UsesShared /> },
  { file: "scenarios/deep-words.ts", draw: <Deep /> },
  { file: "scenarios/cycle-b.ts", draw: <Cycle /> },
  { file: "scenarios/cycle-a.ts", draw: <CycleNear /> },
  { file: "scenarios/i18n.json", draw: <JsonWords /> },
  { file: "scenarios/grow.tsx", draw: <Grow /> },
  { file: "scenarios/keyed.tsx", draw: <Keyed /> },
  { file: "scenarios/card.module.css", draw: <Styled /> },
  { file: "lab.css", draw: <><span data-v className="lab-mark" /><Count /></> },
];

export function App() {
  return (
    <main>
      <h1>Hot lab</h1>
      {SCENARIOS.map((s) => (
        <section key={s.file} data-file={s.file}>
          <h2>{s.file}</h2>
          {s.draw}
        </section>
      ))}
    </main>
  );
}
