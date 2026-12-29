/**
 * The admin's screens, as the sidebar lists them.
 */
import * as React from "react"
import {
  ActivityIcon, BotIcon, BracesIcon, ClockIcon, DatabaseBackupIcon, FlaskConicalIcon, ImageIcon,
  LanguagesIcon, LayersIcon, LockIcon, LogInIcon, MailIcon, ScrollTextIcon, SettingsIcon, SlidersHorizontalIcon, WebhookIcon,
} from "lucide-react"
import { tr } from "../i18n"
import type { Tool } from "../agent/bridge"
import { backupsTools, jobsTools, logsTools } from "./tools"
import { loadAfresh } from "../load"

/** A screen's module loaded when it is first shown, its component `name`. */
export const later = <K extends string>(load: () => Promise<Record<K, React.ComponentType<any>>>, name: K) =>
  React.lazy(() => loadAfresh(load).then((m) => ({ default: m[name] })))

export type Screen = {
  id: string
  label: () => string
  icon: React.ComponentType<{ className?: string }>
  /** The screen, once it is ported. */
  screen?: React.ComponentType
  /** What an agent may do here, offered as `<id>_<name>` whether the screen is open or not. */
  tools?: Tool[]
}

export const PLATFORM: Screen[] = [
  { id: "system", label: () => tr("System"), icon: ActivityIcon, screen: later(() => import("./system"), "SystemScreen") },
  { id: "logs", label: () => tr("Logs"), icon: ScrollTextIcon, screen: later(() => import("./logs"), "LogsScreen"), tools: logsTools },
  { id: "backups", label: () => tr("Backups"), icon: DatabaseBackupIcon, screen: later(() => import("./backups"), "BackupsScreen"), tools: backupsTools },
  { id: "jobs", label: () => tr("Jobs"), icon: ClockIcon, screen: later(() => import("./jobs"), "JobsScreen"), tools: jobsTools },
  { id: "queues", label: () => tr("Queues"), icon: LayersIcon, screen: later(() => import("./queues"), "QueuesScreen") },
  { id: "sql", label: () => "SQL", icon: BracesIcon, screen: later(() => import("./sql"), "SqlScreen") },
  { id: "api", label: () => "API", icon: WebhookIcon, screen: later(() => import("./api"), "ApiScreen") },
  { id: "media", label: () => tr("Media"), icon: ImageIcon, screen: later(() => import("./media"), "MediaScreen") },
  { id: "environment", label: () => tr("Environment"), icon: SettingsIcon, screen: later(() => import("./environment"), "EnvironmentScreen") },
  { id: "signin", label: () => tr("Sign-in"), icon: LogInIcon, screen: later(() => import("./signin"), "SignInScreen") },
  { id: "superusers", label: () => tr("Administrators"), icon: LockIcon, screen: later(() => import("./collection"), "SuperusersScreen") },
  { id: "mail", label: () => tr("Mail"), icon: MailIcon, screen: later(() => import("./mail"), "MailScreen") },
  { id: "agents", label: () => "MCP", icon: BotIcon, screen: later(() => import("./agents"), "AgentsScreen") },
  { id: "tests", label: () => tr("Tests"), icon: FlaskConicalIcon, screen: later(() => import("./tests"), "TestsScreen") },
  { id: "translations", label: () => tr("Translations"), icon: LanguagesIcon, screen: later(() => import("./translations"), "TranslationsScreen") },
  { id: "settings", label: () => tr("Settings"), icon: SlidersHorizontalIcon, screen: later(() => import("./settings"), "SettingsScreen") },
]

export const byId = (id: string) => PLATFORM.find((s) => s.id === id)
