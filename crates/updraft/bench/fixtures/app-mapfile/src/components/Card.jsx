import { useState } from "react";

const sizes = {
  sm: "px-2 py-1 text-xs",
  md: "px-4 py-2 text-sm",
  lg: "px-6 py-3 text-base lg:text-lg",
};

export function Card({ title, size = "md", children }) {
  const [open, setOpen] = useState(false);
  return (
    <section
      className={`prose-card group/card relative isolate overflow-hidden ${open ? "ring-2 ring-brand-500" : "ring-0"}`}
      data-state={open ? "open" : "closed"}
    >
      <header className="flex items-center justify-between gap-x-4 border-b border-gray-200 pb-4 dark:border-white/10">
        <h2 className="font-display text-xl/7 font-semibold text-gray-900 group-hover/card:text-brand-500">{title}</h2>
        <button
          className={`btn ${sizes[size]} data-[state=open]:rotate-180 aria-expanded:bg-brand-50 motion-safe:transition-transform`}
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          <span className="sr-only">Toggle</span>
          <svg className="size-4 fill-current stroke-[1.5]" viewBox="0 0 20 20" />
        </button>
      </header>
      <div className="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-3 3xl:grid-cols-6 [&>*]:min-w-0">
        {children}
      </div>
      <p className="mt-6 line-clamp-3 text-[13px] leading-[1.6] text-gray-600 *:text-inherit has-[a]:underline">
        A card with <a href="#">a link</a>.
      </p>
      <div className="pointer-events-none absolute inset-x-0 -bottom-px h-px bg-gradient-to-r from-transparent via-brand-500/40 to-transparent" />
      <div className="animate-wiggle hocus:scale-105 peer-checked:hidden max-sm:hidden tab-4 [--gutter:--spacing(6)] px-(--gutter)" />
    </section>
  );
}
