import * as React from "react"
import { cn } from "cn"

import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"
import { flagOf } from "@/lib/flags"

type AuthLanguage = {
  /** Its code, such as "en": what `onLanguageChange` is given when it is chosen. */
  value: string
  /** Its name in its own language, such as "Français", read out by screen readers. */
  label: string
  /** Its flag, in a circle. Without one, its short name. */
  flag?: React.ReactNode
  /** A short name for when there is no flag, such as "FR"; the code when there is neither. */
  short?: string
}

/**
 * A sign-in page: the product's mark and name, a card with a title and what the app puts in it, the languages
 * under it, and small print.
 */
function AuthCard({
  brand,
  mark,
  home = "./",
  title,
  description,
  footnote,
  languages = [],
  language,
  onLanguageChange,
  languagesLabel = "Language",
  flags = false,
  children,
}: {
  brand?: React.ReactNode
  mark?: React.ReactNode
  home?: string
  title: React.ReactNode
  description?: React.ReactNode
  footnote?: React.ReactNode
  languages?: AuthLanguage[]
  language?: string
  onLanguageChange?: (language: string) => void
  languagesLabel?: string
  flags?: boolean
  children?: React.ReactNode
}) {
  return (
    <div data-slot="auth-card" className="flex min-h-svh w-full flex-col items-center justify-center gap-6 bg-muted p-4 md:p-10">
      <div className="flex w-full max-w-sm flex-col gap-6">
        {(brand || mark) && (
          <a href={home} className="flex items-center gap-2 self-center font-medium">
            {mark && <span className="flex size-6 items-center justify-center rounded-md bg-primary text-primary-foreground [&_svg]:size-4">{mark}</span>}
            {brand}
          </a>
        )}
        <Card>
          <CardHeader className="text-center">
            <CardTitle className="text-xl">{title}</CardTitle>
            {description && <CardDescription>{description}</CardDescription>}
          </CardHeader>
          <CardContent>{children}</CardContent>
        </Card>
        {languages.length > 0 && language !== undefined && (
          <div className="flex items-center justify-center gap-1" role="group" aria-label={languagesLabel}>
            {languages.map((entry) => {
              const chosen = language === entry.value
              const flag = entry.flag ?? (flags ? flagOf(entry.value) : null)
              return (
                <button
                  key={entry.value}
                  type="button"
                  className={cn(
                    "transition",
                    flag
                      ? cn("size-8 overflow-hidden rounded-full border-2", chosen ? "border-primary" : "border-transparent opacity-60 hover:opacity-100")
                      : cn("h-8 px-2 text-xs font-medium", chosen ? "text-foreground" : "text-muted-foreground hover:text-foreground"),
                  )}
                  aria-label={entry.label}
                  aria-pressed={chosen}
                  onClick={() => onLanguageChange?.(entry.value)}
                >
                  <span className="grid size-full place-items-center [&>svg]:size-full">{flag || (entry.short ?? entry.value)}</span>
                </button>
              )
            })}
          </div>
        )}
        {footnote && <p className="px-6 text-center text-xs text-balance text-muted-foreground">{footnote}</p>}
      </div>
    </div>
  )
}

export { AuthCard, type AuthLanguage }
