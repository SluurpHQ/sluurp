/**
 * Code loaded when first needed (a screen, the palette). A load that fails because the server is restarting, or
 * because a deploy replaced the admin's files (this page's chunks may be gone), waits until the server answers and
 * loads the admin afresh, once a minute at most: a second failure shows as the error it is.
 */
const KEY = "sluurp.admin.reloaded"

export function loadAfresh<T>(load: () => Promise<T>): Promise<T> {
  return load().catch(async (error) => {
    let last = 0
    try {
      last = Number(sessionStorage.getItem(KEY)) || 0
    } catch {}
    if (Date.now() - last < 60_000) throw error
    for (let i = 0; i < 30; i++) {
      if (await fetch("/api/health", { cache: "no-store" }).then((r) => r.ok, () => false)) break
      await new Promise((r) => setTimeout(r, 1000))
    }
    try {
      sessionStorage.setItem(KEY, String(Date.now()))
    } catch {}
    location.reload()
    return new Promise<T>(() => {})
  })
}
