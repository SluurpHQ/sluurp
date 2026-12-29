import { useState } from "react"
import { DropletIcon, SearchIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { SidebarTrigger, SidebarProvider } from "@/components/ui/sidebar"
import { AppHeader } from "@/components/sluurp/app-header"
import { AuthCard } from "@/components/sluurp/auth-card"
import { ErrorCard } from "@/components/sluurp/error-card"
import { FormDialog } from "@/components/sluurp/form-dialog"
import { Lightbox } from "@/components/sluurp/lightbox"
import { ScrollRow } from "@/components/sluurp/scroll-row"
import { TimeAgo } from "@/components/sluurp/time-ago"

const thrown = (() => {
  try {
    ;(null as any).title
  } catch (e) {
    return e
  }
})()

const picture = (seed: number) => `https://picsum.photos/seed/${seed}/1200/800`

export const appHeader = {
  Default: () => (
    <SidebarProvider className="min-h-0">
      <AppHeader
        className="relative w-full"
        start={<SidebarTrigger />}
        crumbs={[{ label: "Projects", href: "#" }, { label: "Sluurp", href: "#" }, { label: "Settings" }]}
        tools={
          <Button variant="ghost" size="icon-sm" aria-label="Search">
            <SearchIcon />
          </Button>
        }
      />
    </SidebarProvider>
  ),
  Tinted: () => <AppHeader className="relative" tint="#0f766e" crumbs={[{ label: "School", href: "#" }, { label: "Planning" }]} />,
}

export const authCard = {
  Default: () => {
    const [language, setLanguage] = useState("en")
    return (
      <AuthCard
        brand="Sluurp"
        mark={<DropletIcon />}
        title={language === "fr" ? "Bon retour" : "Welcome back"}
        description="Sign in with your email"
        languages={[
          { value: "en", label: "English" },
          { value: "fr", label: "Français" },
          { value: "ro", label: "Română" },
        ]}
        language={language}
        onLanguageChange={setLanguage}
        flags
        footnote="By continuing you agree to the terms."
      >
        <form className="grid gap-4">
          <div className="grid gap-2">
            <Label htmlFor="auth-email">Email</Label>
            <Input id="auth-email" type="email" placeholder="you@example.com" />
          </div>
          <Button>Continue</Button>
        </form>
      </AuthCard>
    )
  },
}

export const errorCard = {
  Default: () => <ErrorCard className="max-w-md" error={thrown} />,
}

export const formDialog = {
  Default: () => {
    const [open, setOpen] = useState(false)
    return (
      <>
        <Button onClick={() => setOpen(true)}>Rename</Button>
        <FormDialog open={open} onOpenChange={setOpen} title="Rename project" description="A new name, seen by everyone." onSave={() => new Promise((r) => setTimeout(r, 500))}>
          <Input defaultValue="Sluurp" aria-label="Name" />
        </FormDialog>
      </>
    )
  },
}

export const lightbox = {
  Default: () => {
    const [open, setOpen] = useState(false)
    return (
      <>
        <Button onClick={() => setOpen(true)}>Open pictures</Button>
        <Lightbox open={open} onOpenChange={setOpen} items={[1, 2, 3].map((n) => ({ src: picture(n), caption: `Picture ${n}` }))} />
      </>
    )
  },
}

export const scrollRow = {
  Default: () => (
    <ScrollRow className="max-w-md" inView={8}>
      {Array.from({ length: 16 }, (_, i) => (
        <Button key={i} variant={i === 8 ? "default" : "outline"} size="sm" className="mr-2 shrink-0">
          Tab {i + 1}
        </Button>
      ))}
    </ScrollRow>
  ),
}

export const timeAgo = {
  Default: () => (
    <ul className="grid gap-1 text-sm">
      <li>
        <TimeAgo time={Date.now() - 30_000} />
      </li>
      <li>
        <TimeAgo time={Date.now() - 3 * 3600_000} />
      </li>
      <li>
        <TimeAgo time={Date.now() + 2 * 86400_000} />
      </li>
    </ul>
  ),
}
