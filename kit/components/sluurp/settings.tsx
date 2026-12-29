import * as React from "react"
import { cn } from "cn"

/** A settings page's card, its sections spaced apart. */
function SettingsFrame({ className, ...props }: React.ComponentProps<"div">) {
  return <div data-slot="settings-frame" className={cn("grid gap-10 rounded-xl border bg-card p-4 text-card-foreground md:p-6", className)} {...props} />
}

/** A titled group of settings, linkable by its `id`. */
function SettingsSection({ title, about, id, className, children, ...props }: Omit<React.ComponentProps<"section">, "title"> & { title: React.ReactNode; about?: React.ReactNode }) {
  const made = React.useId()
  const name = id ?? made
  return (
    <section data-slot="settings-section" id={id} className={cn("grid gap-3", className)} aria-labelledby={`${name}-title`} {...props}>
      <div className="flex items-center gap-3">
        <h2 id={`${name}-title`} className="shrink-0 text-xs font-medium tracking-wide text-muted-foreground uppercase">
          {title}
        </h2>
        <span className="h-px flex-1 bg-border" aria-hidden="true" />
      </div>
      {about && <p className="text-sm text-muted-foreground">{about}</p>}
      {children}
    </section>
  )
}

export { SettingsFrame, SettingsSection }
