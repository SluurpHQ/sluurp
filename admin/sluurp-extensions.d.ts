/** The admin's extensions, made by the host's bundler plugin: each file of the app's and its plugins' `admin/` folders. */
declare module "sluurp:extensions" {
  const found: { name: string; plugin: string | null; module: Record<string, any> }[]
  export default found
}

/** The app's own stories (its `*.stories.tsx`), made by the host's bundler plugin: for the Storyboard. */
declare module "sluurp:stories" {
  const found: { path: string; module: Record<string, any> }[]
  export default found
}

/** A stylesheet an extension imports for itself: bundled with the admin. */
declare module "*.css"
