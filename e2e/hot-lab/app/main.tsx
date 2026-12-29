import { createRoot } from "react-dom/client";
import { App } from "./app.tsx";

(globalThis as any).__boot = Date.now();
createRoot(document.getElementById("app")!).render(<App />);
