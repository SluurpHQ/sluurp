/**
 * Whether the server answers: asked every 10 s while the admin is shown, and at once when it is shown again or the
 * network comes back. When it stops answering, a toast says so and stays, asked again every 2 s; when it answers
 * again, the toast goes and a short one says so.
 */
import { toast } from "@/components/ui/toast"
import { tr } from "../i18n"

const EVERY = 10_000
const AGAIN = 2_000

let away: string | undefined
let timer: ReturnType<typeof setTimeout> | undefined
let asking = false

async function answers(): Promise<boolean> {
  try {
    const r = await fetch("/api/health", { cache: "no-store", signal: AbortSignal.timeout(5_000) })
    return r.ok
  } catch {
    return false
  }
}

async function ask() {
  clearTimeout(timer)
  if (asking) return
  asking = true
  const ok = await answers()
  asking = false
  if (!ok && !away) {
    away = toast.add({ title: tr("The server is not answering"), description: tr("Trying again…"), type: "error", priority: "high", timeout: 0 })
  } else if (ok && away) {
    toast.close(away)
    away = undefined
    toast.add({ title: tr("Connected again"), type: "success" })
  }
  if (document.visibilityState === "visible") timer = setTimeout(ask, away ? AGAIN : EVERY)
}

/** Started once, kept over a hot update. */
export function watchServer() {
  const g = globalThis as { __sluurpReach?: boolean }
  if (g.__sluurpReach) return
  g.__sluurpReach = true
  addEventListener("online", () => void ask())
  addEventListener("offline", () => void ask())
  document.addEventListener("visibilitychange", () => void (document.visibilityState === "visible" ? ask() : clearTimeout(timer)))
  timer = setTimeout(ask, EVERY)
}
