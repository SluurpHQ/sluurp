/** This person's own preferences for the admin: how it looks (this browser), and what its sidebar lists (their account). */
import { useSignal } from "@sluurp/react"
import { MonitorIcon, MoonIcon, SunIcon } from "lucide-react"

import { Checkbox } from "@/components/ui/checkbox"
import { Label } from "@/components/ui/label"
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { ThemePicker } from "@/components/sluurp/theme-picker"
import { screensOf, titleOf, useExtensions } from "../extensions"
import { tr } from "../i18n"
import { sidebarHidden, toggle } from "../prefs"
import { appearance, setAppearance, theme, type Appearance } from "../theme"
import { PLATFORM } from "."
import { Page, Section } from "./parts"

const GROUPS = [
  { id: "platform", label: () => tr("Platform") },
  { id: "extensions", label: () => tr("Extensions") },
  { id: "collections", label: () => tr("Collections") },
  { id: "managed", label: () => tr("Managed") },
]

/** One thing the sidebar may list, ticked while it does. */
function Row({ id, label, icon: Icon }: { id: string; label: string; icon?: React.ComponentType<{ className?: string }> }) {
  const [hidden] = useSignal(sidebarHidden)
  return (
    <Label className="flex h-9 items-center gap-2.5 rounded-md px-2 font-normal hover:bg-accent/50">
      <Checkbox checked={!hidden.includes(id)} onCheckedChange={() => sidebarHidden.change(toggle(sidebarHidden.peek(), id))} />
      {Icon && <Icon className="size-4 shrink-0 text-muted-foreground" />}
      <span className="truncate">{label}</span>
    </Label>
  )
}

export function PreferencesScreen() {
  const all = useExtensions()
  const [mode] = useSignal(appearance)
  const [mine] = useSignal(theme.mine)
  return (
    <Page>
      <Section title={tr("Appearance")} description={tr("Light, dark, or as your computer is set. Kept in this browser.")}>
        <Tabs value={mode} onValueChange={(v) => setAppearance(v as Appearance)}>
          <TabsList>
            <TabsTrigger value="system"><MonitorIcon />{tr("System")}</TabsTrigger>
            <TabsTrigger value="light"><SunIcon />{tr("Light")}</TabsTrigger>
            <TabsTrigger value="dark"><MoonIcon />{tr("Dark")}</TabsTrigger>
          </TabsList>
        </Tabs>
      </Section>
      <Section title={tr("Theme")} description={tr("The admin's colours: one of Sluurp's, one of shadcn's, or one made from a palette. The die picks one for you.")}>
        <ThemePicker className="max-w-sm" value={typeof mine === "string" ? mine : null} onValueChange={(name) => theme.choose(name)} defaultLabel={tr("Default")} />
      </Section>
      <Section title={tr("Sidebar")} description={tr("The groups and screens the sidebar lists, for you, wherever you sign in. A screen left out still opens from Search (Ctrl K).")}>
        <p className="text-sm font-medium">{tr("Groups")}</p>
        <div className="grid gap-1 sm:grid-cols-2 lg:grid-cols-4">
          {GROUPS.map((g) => <Row key={g.id} id={`group:${g.id}`} label={g.label()} />)}
        </div>
        <p className="mt-4 text-sm font-medium">{tr("Screens")}</p>
        <div className="grid gap-1 sm:grid-cols-2 lg:grid-cols-3">
          {PLATFORM.map((s) => <Row key={s.id} id={s.id} label={s.label()} icon={s.icon} />)}
          {screensOf(all).map((e) => <Row key={e.name} id={e.name} label={titleOf(e)} icon={e.module.icon} />)}
        </div>
      </Section>
      {all.map((e) => e.module.Preferences && <e.module.Preferences key={e.name} />)}
    </Page>
  )
}
