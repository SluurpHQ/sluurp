import * as React from "react"
import { cn } from "cn"

/**
 * A button with a menu beside it: the main action, and a small button opening its choices. Pointing at the menu
 * button (or opening it) joins the two into one shape, the menu's side a little darker, so it reads as part of the
 * same control. Put `data-split="main"` on the action and `data-split="menu"` on the menu's trigger.
 */
function SplitButton({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="split-button"
      className={cn(
        "group/split flex items-stretch [&>[data-split]]:bg-clip-border",
        "[&>[data-split=menu]]:rounded-l-none",
        "[&:has(>[data-split=menu]:hover,>[data-split=menu][data-popup-open])>[data-split=main]]:rounded-r-none",
        "[&:has(>[data-split=menu]:hover,>[data-split=menu][data-popup-open])>[data-split=main]]:bg-accent",
        "[&>[data-split=menu]:hover]:bg-[color-mix(in_oklab,var(--accent),var(--foreground)_4%)]",
        "[&>[data-split=menu][data-popup-open]]:bg-[color-mix(in_oklab,var(--accent),var(--foreground)_4%)]",
        // Joined, a darker line where the two meet.
        "[&>[data-split=menu]:hover]:border-l-[color-mix(in_oklab,var(--accent),var(--foreground)_18%)]",
        "[&>[data-split=menu][data-popup-open]]:border-l-[color-mix(in_oklab,var(--accent),var(--foreground)_18%)]",
        className,
      )}
      {...props}
    />
  )
}

export { SplitButton }
