import * as React from "react"
import { cn } from "cn"

/** Terms and their details: one under the other on a phone, side by side from a medium container up. */
function DescriptionList({
  items,
  className,
  children,
  ...props
}: React.ComponentProps<"dl"> & { items?: { term: React.ReactNode; details: React.ReactNode }[] }) {
  return (
    <div className="@container">
      <dl data-slot="description-list" className={cn("grid grid-cols-1 text-sm/6 @md:grid-cols-[minmax(10rem,30%)_auto]", className)} {...props}>
        {items
          ? items.map((item, i) => (
              <React.Fragment key={i}>
                <DescriptionTerm>{item.term}</DescriptionTerm>
                <DescriptionDetails>{item.details}</DescriptionDetails>
              </React.Fragment>
            ))
          : children}
      </dl>
    </div>
  )
}

function DescriptionTerm({ className, ...props }: React.ComponentProps<"dt">) {
  return (
    <dt
      data-slot="description-term"
      className={cn("col-start-1 border-t pt-3 text-muted-foreground first:border-none @md:py-3 @md:[&:nth-child(1)]:border-none", className)}
      {...props}
    />
  )
}

function DescriptionDetails({ className, ...props }: React.ComponentProps<"dd">) {
  return <dd data-slot="description-details" className={cn("pt-1 pb-3 @md:border-t @md:py-3 @md:[&:nth-child(2)]:border-none", className)} {...props} />
}

export { DescriptionList, DescriptionTerm, DescriptionDetails }
