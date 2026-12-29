/**
 * What an agent may do from the admin's screens, offered whether a screen is open or not: kept apart from the
 * screens, which load only when shown.
 */
import type { Tool } from "../agent/bridge"
import { obj, str } from "../agent/schema"
import { api } from "../session"

/** How many log entries a page of the Logs screen, and its tool, take. */
export const LOGS_PAGE = 100

/** The Logs screen's tools, for agents: named `logs_<name>`. */
export const logsTools: Tool[] = [
  { name: "search", description: "The server's request log, newest first (up to 100): time, method, path, status, ms, IP and who. `query` as the Logs screen takes it, e.g. status:5xx and path:/api/* and time>now-2h; empty for the latest.", input: obj({ query: str("The filter, as typed in the Logs screen") }), run: async (i) => JSON.stringify((await api().send("/logs", { query: { where: String(i.query ?? "").trim() || undefined, limit: LOGS_PAGE } })).items, null, 1) },
]

/** The Backups screen's tools, for agents: named `backups_<name>`. */
export const backupsTools: Tool[] = [
  { name: "list", description: "The backups kept (name, why, when, size, projects) and the schedule they are taken on.", input: obj(), run: async () => {
    const [l, p] = await Promise.all([api().send("/backups"), api().send("/backups/schedule")])
    return JSON.stringify({ backups: l.items, schedule: p }, null, 1)
  } },
  { name: "take", description: "Take a backup of every project now. Answers the backup made.", input: obj(), run: async () => JSON.stringify(await api().send("/backups", { method: "POST", body: {} })) },
  { name: "offsite", description: "Offsite copies: the settings (no secrets), the last copy, check and fetch, and the copies in the bucket.", input: obj(), run: async () => {
    const state = await api().send("/backups/offsite")
    const copies = state.settings.usable ? (await api().send("/backups/offsite/list")).items : []
    return JSON.stringify({ ...state, copies }, null, 1)
  } },
]

/** The Jobs screen's tools, for agents (see `agent/tools.ts`): named `jobs_<name>`. */
export const jobsTools: Tool[] = [
  { name: "list", description: "The app's scheduled jobs: id, name, schedule, whether on, next run and the last runs (when, how long, ok or the error).", input: obj(), run: async () => JSON.stringify((await api().send("/crons")).items, null, 1) },
  { name: "run", description: "Run a scheduled job now, by its id (jobs_list). Answers how the run went.", input: obj({ id: str("The job's id") }, ["id"]), run: async (i) => JSON.stringify(await api().send(`/crons/${encodeURIComponent(String(i.id))}/run`, { method: "POST", body: {} })) },
  { name: "switch", description: "Turn a scheduled job on or off, by its id (jobs_list).", input: obj({ id: str("The job's id"), on: { type: "boolean", description: "true to run on schedule, false to stop" } }, ["id", "on"]), run: async (i) => {
    await api().send(`/crons/${encodeURIComponent(String(i.id))}/enabled`, { method: "PUT", body: { enabled: !!i.on } })
    return `${i.id} is ${i.on ? "on" : "off"}`
  } },
]
