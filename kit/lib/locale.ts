/**
 * The language dates, times and numbers are written in: the page's own (`<html lang>`, which the app's translations
 * set), or the browser's when the page names none.
 */
export const pageLanguage = (): string | undefined => (typeof document !== "undefined" && document.documentElement.lang) || undefined
