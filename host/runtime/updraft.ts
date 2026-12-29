// An app's Tailwind stylesheet, built by Updraft (Sluurp's Tailwind, in the core) with its classes found as
// Tailwind's CLI finds them: byte for byte what `tailwindcss -i entry` writes, built again whenever it is asked.
import { dirname } from "node:path";

type Core = { tailwind(input: string, base: string): string };

/** The stylesheet at `entry` (the app's `@import "tailwindcss"`), with every class the app uses. */
export async function tailwind(core: Core, entry: string): Promise<string> {
  return core.tailwind(entry, dirname(entry));
}

