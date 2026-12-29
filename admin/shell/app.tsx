/**
 * The admin: a sidebar of the platform's screens and the project's collections, a header saying where one is, and
 * the screen the address names; the sign-in screen for somebody signed out.
 */
import { ErrorBoundary } from "@/components/sluurp/error-card"
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { BlocksIcon, CheckIcon, ChevronDownIcon, ChevronRightIcon, ChevronsUpDownIcon, CircleHelpIcon, DatabaseIcon, DropletIcon, LogOutIcon, PlusIcon, SearchIcon, Settings2Icon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuGroup, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { Avatar, AvatarFallback } from "@/components/ui/avatar"
import { Kbd, KbdGroup } from "@/components/ui/kbd"
import {
  Sidebar, SidebarContent, SidebarFooter, SidebarGroup, SidebarGroupAction, SidebarGroupLabel, SidebarHeader, SidebarInset, SidebarMenu,
  SidebarMenuBadge, SidebarMenuButton, SidebarMenuItem, SidebarProvider, SidebarTrigger, useSidebar,
} from "@/components/ui/sidebar"
import { Toaster, toast } from "@/components/ui/toast"
import { AppHeader, type Crumb } from "@/components/sluurp/app-header"
import { boot, booted, collections, counts, project, projects, SAID, signOut, switchProject, who, type Collection, type Said } from "../session"
import { href, where } from "../route"
import { PLATFORM, byId, later } from "../screens"
import { SignIn } from "../screens/sign-in"
import { Tip } from "@/components/sluurp/tip"
import { HeaderSlotTarget } from "../header-slot"
import { SidebarResizer, useSidebarWidth } from "@/components/sluurp/sidebar-resizer"
import { loadPrefs, sidebarFolded, sidebarHidden, toggle } from "../prefs"
import { REORDER_ROW, useReorder } from "@/hooks/use-reorder"
import "../theme"
import { Asking } from "./ask"
import { Palette } from "./palette"
import { loadScopes, screensOf, titleOf, useExtensions, type Extension } from "../extensions"
import { tr } from "../i18n"

const CollectionScreen = later(() => import("../screens/collection"), "CollectionScreen")
const NewCollection = later(() => import("../screens/new-collection"), "NewCollection")
const CollectionSettings = later(() => import("../screens/collection-settings"), "CollectionSettings")
const PreferencesScreen = later(() => import("../screens/preferences"), "PreferencesScreen")
const HelpScreen = later(() => import("../screens/help"), "HelpScreen")

// Started once, kept over a hot update.
if (import.meta.hot) import.meta.hot.data.booting ??= boot()
else void boot()

export function App() {
  const [ready] = useSignal(booted)
  const [name] = useSignal(who)
  return (
    <Toaster>
      <Said />
      <Asking />
      {!ready ? null : name ? <Shell /> : <SignIn />}
    </Toaster>
  )
}

/** What the session says (a failure, a save), as a toast. */
function Said() {
  React.useEffect(() => {
    const on = (e: Event) => {
      const { message, kind, action } = (e as CustomEvent<Said>).detail
      toast.add({ title: message, type: kind, priority: kind === "error" ? "high" : "low", ...(action ? { actionProps: { children: action.label, onClick: action.onClick } } : {}) })
    }
    addEventListener(SAID, on)
    return () => removeEventListener(SAID, on)
  }, [])
  return null
}

function Shell() {
  const [at] = useSignal(where)
  const screen = byId(at.id)
  const all = useExtensions()
  // Signed in: the extensions that ask the server where they show are told.
  React.useEffect(() => void loadScopes(all), [all])
  const extension = screen ? undefined : screensOf(all).find((e) => e.name === at.id)
  const crumbs: Crumb[] =
    at.id === "collections" && at.detail
      ? [{ label: tr("Collections") }, { label: at.detail }, ...(at.more === "settings" ? [{ label: tr("Settings") }] : [])]
      : at.id === "preferences"
        ? [{ label: tr("Preferences") }]
      : at.id === "help"
        ? [{ label: tr("Help") }]
      : screen
        ? [{ label: screen.label() }]
        : extension
          ? [{ label: titleOf(extension) }]
        : [{ label: tr("Collections") }]
  // The records of a collection are the admin's first screen: what an address names nothing else opens.
  const Shown = at.id === "preferences" ? PreferencesScreen : at.id === "help" ? HelpScreen : extension ? extension.module.default : at.id === "collections" || !screen ? CollectionScreen : screen.screen
  return (
    <SidebarProvider style={useSidebarWidth()}>
      <AdminSidebar />
      <SidebarInset className="h-svh min-h-0 overflow-hidden">
        <AppHeader start={<SidebarTrigger className="-ml-1" />} crumbs={crumbs} end={<><HeaderSlotTarget /><HeaderTools /></>} />
        <main id="page" className="flex min-h-0 flex-1 flex-col">
          <ErrorBoundary resetKey={JSON.stringify(at)} className="m-2 w-auto md:m-3">
            <React.Suspense>
              {at.id === "collections" && at.detail && at.more === "settings" ? <CollectionSettings name={at.detail} /> : Shown ? <Shown /> : <NoScreen />}
            </React.Suspense>
          </ErrorBoundary>
        </main>
      </SidebarInset>
    </SidebarProvider>
  )
}

/** An address no screen has. */
function NoScreen() {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
      <p className="text-sm text-muted-foreground">{tr("There is no screen here.")}</p>
      <Button variant="outline" nativeButton={false} render={<a href="#/" />}>
        {tr("Go to the start")}
      </Button>
    </div>
  )
}

function AdminSidebar() {
  const [here] = useSignal(where)
  const [hidden] = useSignal(sidebarHidden)
  const { state, isMobile, setOpenMobile } = useSidebar()
  // On a phone the sidebar covers the page: going somewhere closes it.
  React.useEffect(() => {
    if (isMobile) setOpenMobile(false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [here.id, here.detail])
  const exts = useExtensions()
  const collapsed = state === "collapsed" && !isMobile
  // A group this person keeps out of the sidebar (Preferences); its screens still open from Search.
  const shown = (group: string) => !hidden.includes(`group:${group}`)
  React.useEffect(loadPrefs, [])
  const [all] = useSignal(collections)
  const [name] = useSignal(who)
  const [making, setMaking] = React.useState(false)
  const own = all.filter((c) => !c.name.startsWith("_"))
  // Sluurp's own collections, the administrators aside (they have their screen).
  const managed = all.filter((c) => c.name.startsWith("_") && c.name !== "_superusers")
  return (
    <Sidebar collapsible="icon">
      {making && (
        <React.Suspense>
          <NewCollection onClose={() => setMaking(false)} />
        </React.Suspense>
      )}
      <Palette onNewCollection={() => setMaking(true)} />
      <SidebarHeader>
        <ProjectSwitcher />
        <SearchButton />
      </SidebarHeader>
      {/* The kit's thin scrollbar, seen on hover, where shadcn's sidebar has none. */}
      <SidebarContent className="[scrollbar-width:thin] [&::-webkit-scrollbar]:block">
        {shown("platform") && (
          <FoldGroup id="platform" label={tr("Platform")}>
            <PlatformMenu />
          </FoldGroup>
        )}
        {screensOf(exts).length > 0 && shown("extensions") && (
          <FoldGroup id="extensions" label={tr("Extensions")}>
            <ExtensionMenu />
          </FoldGroup>
        )}
        {/* Collapsed to icons, a column of identical table icons says nothing: one button, and its menu names them. */}
        {collapsed && (shown("collections") || shown("managed")) ? (
          <CollectionsButton own={shown("collections") ? own : []} managed={shown("managed") ? managed : []} />
        ) : (
          <>
            {shown("collections") && (
              <FoldGroup
                id="collections"
                label={tr("Collections")}
                action={
                  <Tip label={tr("New collection")} side="right">
                    <SidebarGroupAction aria-label={tr("New collection")} onClick={() => setMaking(true)}>
                      <PlusIcon />
                    </SidebarGroupAction>
                  </Tip>
                }
              >
                <CollectionMenu list={own} />
              </FoldGroup>
            )}
            {managed.length > 0 && shown("managed") && (
              <FoldGroup id="managed" label={tr("Managed")}>
                <CollectionMenu list={managed} />
              </FoldGroup>
            )}
          </>
        )}
      </SidebarContent>
      <SidebarFooter>
        <SidebarMenu>
          {/* The plugins' docs, to read: apart from the settings above. */}
          <SidebarMenuItem>
            <SidebarMenuButton tooltip={tr("Help")} isActive={here.id === "help"} render={<a href={href("help")} draggable={false} />}>
              <CircleHelpIcon />
              <span>{tr("Help")}</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
          <SidebarMenuItem>
            <UserMenu name={name} />
          </SidebarMenuItem>
        </SidebarMenu>
      </SidebarFooter>
      {/* Its edge to drag wider or narrower, as the first admin had; past a name's worth it folds to icons. */}
      <SidebarResizer />
    </Sidebar>
  )
}

/** Who is signed in: a menu with their preferences and signing out, as the first admin had. */
function UserMenu({ name }: { name: string }) {
  const initial = (name.trim()[0] ?? "?").toUpperCase()
  const face = (
    <Avatar className="size-6 rounded-md">
      <AvatarFallback className="rounded-md text-xs">{initial}</AvatarFallback>
    </Avatar>
  )
  return (
    <DropdownMenu>
      <DropdownMenuTrigger render={<SidebarMenuButton size="lg" tooltip={name} className="data-popup-open:bg-sidebar-accent" />}>
        {face}
        <span className="min-w-0 flex-1 truncate text-left">{name}</span>
        <ChevronsUpDownIcon className="ml-auto size-4" />
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="start" className="min-w-56">
        <DropdownMenuGroup>
        <DropdownMenuLabel className="flex items-center gap-2 font-normal">
          {face}
          <span className="truncate">{name}</span>
        </DropdownMenuLabel>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem render={<a href="#/preferences" />}>
          <Settings2Icon />
          {tr("Preferences")}
        </DropdownMenuItem>
        <DropdownMenuItem onClick={signOut}>
          <LogOutIcon />
          {tr("Sign out")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function CollectionMenu({ list }: { list: Collection[] }) {
  const [at] = useSignal(where)
  const [count] = useSignal(counts)
  const marks = useBadges(count)
  const named = useLabels(list.length)
  // The screen open may take the collections over (Explore roots its tree at the one pressed).
  const over = screensOf(useExtensions()).find((e) => e.name === at.id)?.module.sidebar
  return (
    <SidebarMenu>
      {list.map((c) => (
        <SidebarMenuItem key={c.name}>
          <SidebarMenuButton
            tooltip={named[c.name] ?? c.name}
            isActive={over?.takes(c.name) ? false : at.id === "collections" && at.detail === c.name}
            render={over?.takes(c.name) ? <TakenOver name={c.name} over={over} /> : <a href={href("collections", c.name)} />}
          >
            <DatabaseIcon />
            <span>{named[c.name] ?? c.name}</span>
          </SidebarMenuButton>
          {count.has(c.name) && (
            <SidebarMenuBadge>
              {marks[c.name] ? <span className="mr-1 rounded-full bg-primary px-1.5 text-[10px] text-primary-foreground tabular-nums">{marks[c.name]}</span> : null}
              {count.get(c.name)}
            </SidebarMenuBadge>
          )}
        </SidebarMenuItem>
      ))}
    </SidebarMenu>
  )
}

/**
 * Platform's rows, in the order each person puts them in: dragged (a long press with a finger), or moved with Alt and
 * an arrow key on the row; kept in this browser, where the first admin kept it, a screen added later at its place.
 * Media is the content plugin's library: listed only with it.
 */
function PlatformMenu() {
  const [at] = useSignal(where)
  const order = useReorder("sluurp.admin.platform-order")
  const hasContent = useExtensions().some((e) => e.plugin === "content" || e.name === "content" || e.name.startsWith("content-"))
  const byId = new Map(PLATFORM.map((s) => [s.id, s]))
  const [hidden] = useSignal(sidebarHidden)
  // What this person keeps out of the sidebar (Preferences) is left out; Search still finds it.
  const ids = order.ordered(PLATFORM.filter((s) => (s.id !== "media" || hasContent) && !hidden.includes(s.id)).map((s) => s.id))
  return (
    <SidebarMenu>
      {ids.map((id) => {
        const s = byId.get(id)!
        return (
          <SidebarMenuItem key={id} className={REORDER_ROW} {...order.row(id, ids)}>
            <SidebarMenuButton tooltip={s.label()} isActive={at.id === s.id} render={<a href={href(s.id)} draggable={false} />}>
              <s.icon />
              <span>{s.label()}</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
        )
      })}
    </SidebarMenu>
  )
}

/** The extensions' numbers beside the collections (entries waiting for review), asked again as the counts change. */
function useBadges(count: Map<string, number>) {
  const exts = useExtensions()
  const [marks, setMarks] = React.useState<Record<string, number>>({})
  React.useEffect(() => {
    const asking = exts.flatMap((e) => (e.module.badges ? [e.module.badges().catch(() => ({}))] : []))
    if (!asking.length) return
    let gone = false
    void Promise.all(asking).then((all) => !gone && setMarks(Object.assign({}, ...all)))
    return () => void (gone = true)
  }, [exts, count])
  return marks
}

/** A collection in the sidebar while a screen takes them over: pressed, it is picked; dragged, it is carried in. */
function TakenOver({ name, over, ...props }: React.ComponentProps<"button"> & { name: string; over: NonNullable<Extension["module"]["sidebar"]> }) {
  const [active] = useSignal(over.active)
  return (
    <button
      type="button"
      {...props}
      data-active={active === name || undefined}
      draggable
      onClick={() => over.pick(name)}
      onDragStart={(e) => {
        e.dataTransfer.setData("application/x-sluurp-collection", name)
        e.dataTransfer.effectAllowed = "copy"
        over.drag(name)
      }}
      onDragEnd={() => over.drag("")}
    />
  )
}

/** What the extensions call collections (a page's table by its page), asked again as the collections change. */
function useLabels(changed: number) {
  const exts = useExtensions()
  const [named, setNamed] = React.useState<Record<string, string>>({})
  React.useEffect(() => {
    const asking = exts.flatMap((e) => (e.module.labels ? [e.module.labels().catch(() => ({}))] : []))
    if (!asking.length) return
    let gone = false
    void Promise.all(asking).then((all) => !gone && setNamed(Object.assign({}, ...all)))
    return () => void (gone = true)
  }, [exts, changed])
  return named
}

/** The extensions' tools, at the end of every screen's header. */
function HeaderTools() {
  const tools = useExtensions().filter((e) => e.module.HeaderTool)
  if (!tools.length) return null
  return (
    <div className="flex items-center gap-1">
      {tools.map((e) => {
        const Tool = e.module.HeaderTool!
        return <Tool key={e.name} />
      })}
    </div>
  )
}

/** The extensions' screens, in an order of each person's own too, as Platform's are. */
function ExtensionMenu() {
  const [at] = useSignal(where)
  const order = useReorder("sluurp.admin.extensions-order")
  const screens = screensOf(useExtensions())
  const byName = new Map(screens.map((e) => [e.name, e]))
  const [hidden] = useSignal(sidebarHidden)
  const names = order.ordered(screens.map((e) => e.name).filter((n) => !hidden.includes(n)))
  // Their numbers (updates waiting), asked again as the counts change.
  const [count] = useSignal(counts)
  const [numbers, setNumbers] = React.useState<Record<string, number>>({})
  React.useEffect(() => {
    let gone = false
    const asking = screens.filter((e) => e.module.count)
    void Promise.all(asking.map((e) => e.module.count!().catch(() => 0))).then((got) => !gone && setNumbers(Object.fromEntries(asking.map((e, i) => [e.name, got[i]!]))))
    return () => void (gone = true)
  }, [screens.length, count])
  return (
    <SidebarMenu>
      {names.map((name) => {
        const e = byName.get(name)!
        const Icon = e.module.icon ?? BlocksIcon
        return (
          <SidebarMenuItem key={e.name} className={REORDER_ROW} {...order.row(name, names)}>
            <SidebarMenuButton tooltip={titleOf(e)} isActive={at.id === e.name} render={<a href={href(e.name)} draggable={false} />}>
              <Icon />
              <span>{titleOf(e)}</span>
            </SidebarMenuButton>
            {numbers[e.name] ? <SidebarMenuBadge>{numbers[e.name]}</SidebarMenuBadge> : null}
          </SidebarMenuItem>
        )
      })}
    </SidebarMenu>
  )
}

/**
 * A sidebar group, folded and unfolded by its label, as each person leaves it: kept on their account, so another
 * browser opens the same way. `action` sits at the label's end (a new collection).
 */
function FoldGroup({ id, label, action, children }: { id: string; label: string; action?: React.ReactNode; children: React.ReactNode }) {
  const [folded] = useSignal(sidebarFolded)
  const open = !folded.includes(id)
  return (
    <SidebarGroup role="group" aria-label={label}>
      <SidebarGroupLabel render={<button type="button" aria-expanded={open} onClick={() => sidebarFolded.change(toggle(sidebarFolded.peek(), id))} />} className="cursor-default">
        {label}
        <ChevronDownIcon className={cn("ml-1 size-3 transition-transform", !open && "-rotate-90")} />
      </SidebarGroupLabel>
      {action}
      {open && children}
    </SidebarGroup>
  )
}

/** Every collection behind one button, for the sidebar folded to icons: its menu names them, Managed after. */
function CollectionsButton({ own, managed }: { own: Collection[]; managed: Collection[] }) {
  const [at] = useSignal(where)
  const item = (c: Collection) => (
    <DropdownMenuItem key={c.name} render={<a href={href("collections", c.name)} />}>
      {c.name}
      {at.id === "collections" && at.detail === c.name && <CheckIcon className="ml-auto" />}
    </DropdownMenuItem>
  )
  return (
    <SidebarGroup>
      <SidebarMenu>
        <SidebarMenuItem>
          <DropdownMenu>
            <DropdownMenuTrigger render={<SidebarMenuButton tooltip={tr("Collections")} isActive={at.id === "collections"} />}>
              <DatabaseIcon />
              <span>{tr("Collections")}</span>
            </DropdownMenuTrigger>
            <DropdownMenuContent side="right" align="start" className="max-h-[70vh] min-w-56">
              {own.length > 0 && (
                <DropdownMenuGroup>
                  <DropdownMenuLabel>{tr("Collections")}</DropdownMenuLabel>
                  {own.map(item)}
                </DropdownMenuGroup>
              )}
              {managed.length > 0 && (
                <DropdownMenuGroup>
                  <DropdownMenuLabel>{tr("Managed")}</DropdownMenuLabel>
                  {managed.map(item)}
                </DropdownMenuGroup>
              )}
            </DropdownMenuContent>
          </DropdownMenu>
        </SidebarMenuItem>
      </SidebarMenu>
    </SidebarGroup>
  )
}

/** The project open here, and the others to switch to. */
function ProjectSwitcher() {
  const [current] = useSignal(project)
  const [all] = useSignal(projects)
  return (
    <SidebarMenu>
      <SidebarMenuItem>
        <DropdownMenu>
          <DropdownMenuTrigger render={<SidebarMenuButton size="lg" aria-label={tr("Project")} />}>
            <span className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-brand text-white"><DropletIcon className="size-4" /></span>
            <span className="grid flex-1 text-left leading-tight">
              <span className="truncate font-semibold">Sluurp</span>
              <span className="truncate text-xs text-muted-foreground">{current}</span>
            </span>
            <ChevronsUpDownIcon className="ml-auto" />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" className="min-w-56">
            <DropdownMenuGroup>
              <DropdownMenuLabel>{tr("Projects")}</DropdownMenuLabel>
              {all.map((p) => (
                <DropdownMenuItem key={p} onClick={() => p !== current && void switchProject(p)}>
                  {p}
                  {p === current && <CheckIcon className="ml-auto" />}
                </DropdownMenuItem>
              ))}
            </DropdownMenuGroup>
          </DropdownMenuContent>
        </DropdownMenu>
      </SidebarMenuItem>
    </SidebarMenu>
  )
}

/** The palette's way in: looks like a search box, and says its shortcut. */
function SearchButton() {
  const mac = /Mac|iPhone|iPad/.test(navigator.platform)
  return (
    <SidebarMenu>
      <SidebarMenuItem>
        <SidebarMenuButton
          tooltip={tr("Search")}
          // As a field: the input's border and ground, its padding; folded to an icon, the sidebar's own button.
          className="h-8 rounded-lg border border-input bg-background px-2.5 text-muted-foreground hover:bg-background hover:text-foreground dark:bg-input/30 group-data-[collapsible=icon]:border-transparent group-data-[collapsible=icon]:bg-transparent"
          onClick={() => document.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: !mac, metaKey: mac }))}
        >
          <SearchIcon />
          <span className="flex-1">{tr("Search")}</span>
          <KbdGroup className="group-data-[collapsible=icon]:hidden">
            <Kbd className="border bg-transparent">{mac ? "⌘" : "Ctrl"}</Kbd>
            <Kbd className="border bg-transparent">K</Kbd>
          </KbdGroup>
        </SidebarMenuButton>
      </SidebarMenuItem>
    </SidebarMenu>
  )
}
