import { createRoot } from "react-dom/client"
import { reportErrors } from "@sluurp/react"

import { ErrorBoundary } from "@/components/sluurp/error-card"
import { framed } from "./extensions"
import { i18n } from "./i18n"
import { App } from "./shell/app"
import { watchServer } from "./shell/reach"

if (!framed()) watchServer()

// Kept over a hot update while developing; made once in a release, which has none.
const root = import.meta.hot ? (import.meta.hot.data.root ??= createRoot(document.getElementById("app")!, reportErrors)) : createRoot(document.getElementById("app")!, reportErrors)
// An extension's frame is drawn alone; otherwise the admin.
const Shown = framed()?.module.Frame ?? App
// What the shell itself throws shows as the kit's error card, not a dev server's overlay; drawn again on the next update.
// Drawn once the reader's language is here (a release fetches it when it is not English): never a first frame in another.
void i18n.ready.then(() =>
  root.render(
    <ErrorBoundary resetKey={Date.now()} className="m-3 w-auto">
      <Shown />
    </ErrorBoundary>,
  ),
)
