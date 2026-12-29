# The Sluurp UI kit

`import { Button } from "sluurp/kit/button.js"` — one module per component, imported by name — the usual components, rebuilt on
Sluurp's signals, no React. Source: `client/kit/*.tsx`; they read only the
theme tokens, so an app restyles them by retuning tokens in its `theme.css`,
never by overriding their classes.

Props that take a value accept a plain value or a signal/function
(`Reactive<T>`); controlled components take `value` + `onChange`.

| Need | Component | Notes |
|---|---|---|
| An action | `Button` | `variant`: default (the one primary action), outline, secondary, ghost (toolbars, Cancel), destructive, link; `size`: sm, default, lg, icon |
| Icon-only action | `Button size="icon"` inside `Tooltip({ label, children })` | always an `aria-label` too |
| Choose one of a few | `Select` / app's `choice()` | never a native select; `NativeSelect` exists only for forms that must post |
| Choose one of many, searchable | `Combobox` | `options` may be a function of the search text, async |
| Several on/off in a row (weekdays, days) | `ToggleGroup type="multiple"` | `variant="outline" size="sm"` |
| One on/off | `Switch` (setting) or `Checkbox` (in a list) | |
| Tags | `TagInput` | |
| Text | `Input`, `Textarea` | bind with `value={signal}` |
| Day | `DatePicker` / app's `dayPicker()` | days are `YYYY-MM-DD` |
| Code | `InputOtp` | |
| Form layout | `Field`, `FieldLabel`, `FieldDescription` | label above control, `gap-3` between rows |
| Modal task | `Dialog({ open, title, description, children, footer })` | footer: ghost Cancel, then the action |
| Destructive confirm | `AlertDialog({ open, title, description, confirmLabel, destructive, onConfirm })` | only when it cannot be undone; prefer undo or a bin |
| Side panel | `Sheet`, `Drawer` (mobile bottom) | |
| Menu of actions | `DropdownMenu({ trigger, items })` | items: label, icon, destructive, separator, checked, onSelect |
| Right-click | `ContextMenu` | |
| Search everything | `Command`, `CommandDialog` | Ctrl K |
| Tabs | `Tabs({ value, onChange, items: [{ value, label, content }] })` | tabs as routes: `#/page/<tab>` |
| One of a few values, as a switch | `ToggleGroup type="single" variant="segmented"` | the Tabs look, radio semantics (not Tabs, which means panels) |
| Code, read or edited | `CodeView({ code, line, tone, numbers, editable, onChange })` | coloured, numbered, one line lit |
| A board to pan and zoom | `InfiniteCanvas({ x, y, zoom, children, ref })` | pluses on device pixels; `ref` gets grab/move/release/zoomBy |
| Status | `Badge` | secondary (neutral), outline (done), destructive (needs action) |
| Message | `Alert`; transient: `toast` / app's `notify`, `complain` | |
| Loading | `Skeleton` | the shape of what is coming, never a spinner on a blank page |
| Data | `Table`, `TableHeader`, `TableRow`, `TableHead`, `TableCell` | inside `rounded-xl border`; numbers `text-right tabular-nums` |
| Grouped content | `Card`, `CardHeader`, `CardTitle`, `CardContent` | |
| Chart | `Chart` | |
| Progress | `Progress`, `Slider` | |
| Shell | `Sidebar*`, `Breadcrumb`, `Separator`, `ScrollArea`, `ResizablePanelGroup` | sidebar-07 layout |
| Emoji | `EmojiPicker`, `EmojiPanel` | |
| A link's preview | `LinkCard({ href, site, title, description, image })` | picture beside the words from `sm` up |
| Pictures one at a time | `Lightbox({ items: [{ src, caption }], start })` | opened by calling it; ← →, swipe |
| A month to step through | `MonthSwitcher({ value, onChange, locale })` | `YYYY-MM`; a signal it moves, or a getter plus onChange |
| Signing in, an invitation | `AuthCard({ brand, mark, title, description, languages, language, footnote, children })` | the centred login block, languages as flags |
| A form in a dialog | `FormDialog({ title, children, onSave, onError })` | Cancel, Save that waits, Enter saves; closes unless onSave says `false` |
| A label over a value | `Fact({ label, children })` | a form row where nothing is edited |
| Talking with an AI | `ChatPanel({ title, turns, asking, writing, unanswered, onAsk, onStop, onRetry, onEdit, onClear, answerActions, head })` | fed by `sluurp/ai`'s `assistant()` or an agent; turns `{ id, role: user\|assistant\|tool, text }` |
| Where an AI sits | `AgentSidebar({ open, title, subtitle, placement: fixed\|inline, storageKey, children })` | docked and resizable, a sheet on a phone; its body a ChatPanel or anything |
| Asking an AI, floating | `AskField({ value, onAsk, onOpen, count })` | the pill at the foot of what it works on |
| Sizes | `bytes(n)` | "12 kB", "3.4 MB" |
| Other | `Accordion`, `Collapsible`, `Avatar`, `Calendar`, `Carousel`, `HoverCard`, `Popover`, `Pagination`, `Menubar`, `NavigationMenu`, `Image`, `AspectRatio`, `Toggle` | |

Utilities: `cn()` merges classes, `variants()` builds variant classes the
way the kit does.

Focus rings are `focus-visible:ring-[3px] ring-ring/50` everywhere; a custom
interactive element (rare) must match. Menus close on outside click, tooltips
on pointer down, dialogs on Escape — don't reimplement any of it.

## Spreadsheet

`Spreadsheet` (`sluurp/kit`) keeps nothing itself: give it a `store`
(`memoryStore`, `externalStore` for a non-reactive source, or one over Sync
as `sluurp-examples/sheet/app/islands/sheet.tsx` does, the shape kept in a row
"@shape"). Never bake sample cells or a collection name into it: the caller
says where the data is. Extend with `functions` (spread `SHEET_FUNCTIONS`),
`renderers` (named, chosen from the cell menu), `format`; multiplayer
(`others`, `onSelect`, `onHold`, cursors) is injected from outside; a cell
held by someone (`SheetPresence.holds`: typing, Look…, Show as…) is locked
to the rest, and cursors drop a holder who leaves within seconds. Look colours are
TINTS tokens; its marker attributes (`data-sheet`, `mine`, `widen`) avoid
Tailwind's `outline`/`resize` names — keep it that way.

## Copies of kit components: `sluurp add kit`

`sluurp add kit/<name> [--as ui]` copies a component and those it uses (from the binary, `src/kit_copy.rs`) into the app; `sluurp add kit` copies all; a changed file is never overwritten; `sluurp add kit/registry.json` prints the registry. Copies import core (`sluurp/primitives` holds the layer stack, Escape, outside clicks, focus), so they coexist with the built-in kit (example `sluurp-examples/two-kits`, e2e `two-kits.spec.js`). Keep kit files importing only `./x` and `sluurp/*`. Publish to SluurpHQ/kit with `node scripts/publish-kit.mjs --push` on each release.
- `--name brand-button` copies one component as a new one (renamed exports, outside import lines); missing kit deps and npm packages (vendored via npm_source) come along.
