# Design: MikroSchool's look, Apple's principles

## Principles (from Apple's Human Interface Guidelines)

- **Clarity.** Text legible at every size, icons precise, one obvious
  primary action per view. If a screen needs explaining, redesign it.
- **Deference.** The interface steps back for the content: quiet chrome,
  neutral surfaces, colour reserved for meaning and for the content itself
  (a page's cover tints its header, not the other way round).
- **Depth and hierarchy.** Layers say what sits on what: canvas → card →
  popover → dialog. Emphasis comes from size, weight and position before
  colour; one level of shadow, soft (`shadow-xs`).
- **Consistency.** The same thing looks and behaves the same everywhere:
  the kit's components, one focus ring, one set of icons, the same
  placement for the same kind of action (page actions in the header,
  row actions in a trailing "…" menu).
- **Direct manipulation and feedback.** Drag to reorder, click the thing
  to edit it inline, see the result at once; every action answers —
  optimistic where safe, a toast when it failed, never silence.
- **Forgiveness over confirmation.** Undo, a bin, restore. Ask only before
  what cannot be taken back.
- **Progressive disclosure.** Show the common case; put the rest behind a
  "…" menu, a tab or a dialog. Hide what the person cannot change rather
  than showing it disabled.
- **Touch and reach.** Targets at least 44 px on touch (the kit's `sm`
  sizes are for pointer-dense desktop toolbars); long press for what
  right-click and drag do with a mouse; layouts work at 375 px with a 16 px
  gutter.
- **Accessibility is not a mode.** Labels for icon buttons, real roles,
  keyboard paths through everything, contrast ≥ 4.5:1 for text, never
  colour alone for state (a badge has a word).
- **Dark mode is designed**, not inverted: check every screen in both.
- **Motion is quiet**: short transitions that explain a change; honour
  reduced motion.
- **Words.** Short, plain, human; say what happens, not what the code
  does ("Paid — thank you.", not "Payment status: SUCCEEDED").

## Details are the design

Look at every screen you touch, at desktop and at 375 px, inside its dialog
as well as on its page, and check these before calling it done:

- **Nothing overflows its container.** No control wider than its column,
  no horizontal scrollbar in a dialog or card, long text truncates or
  wraps. Controls in a grid cell are `w-full min-w-0`; a fixed-width kit
  control (a date picker) must still fit. A scrollbar you didn't intend is
  a bug.
- **One spacing scale, used the same way everywhere.** Label → its control
  8 px (the kit's `Field`); field → field 16 px (`gap-4`); section →
  section 24 px (`gap-6`); a dialog's body to its footer 24 px. Closer
  means "belongs together": a label must be nearer its control than the
  next field.
- **Alignment.** Left edges line up down a form and a page; controls in a
  row share a height and a baseline; numbers right-aligned and
  `tabular-nums`; icons centred with their text; the dialog's action
  buttons end at the same right edge as the fields above them.
- **Dialogs** with actions have a footer band (`bg-muted/60`, top border, full width) — the kit draws it; pass `footer`.
- **Padding.** The same padding for the same kind of box (cards `p-6`,
  inset boxes `px-3 py-2`, documents `p-6 sm:p-10`); text never touches a
  border.
- **Consistency.** Before building a form, list, dialog or header, find
  the same thing elsewhere in the app and match it: spacing, label style,
  button order and variant, icon, wording. If they differ, make them the
  same (prefer fixing the shared kit component so every screen follows).
- **Compare, don't assume.** Screenshot the new screen next to a sibling
  screen and look for differences in spacing, size and weight.

## The designer eye: a checklist (after Refactoring UI)

Lessons from Wathan and Schoger's *Refactoring UI*, in our words and applied to Sluurp. Run through these on every screen a feature touches, and on every kit widget: measure (`/sluurp-measure.js`), don't guess.

**Start and scope**
- Design the feature, not the shell: the fields and the one action first, navigation later.
- Grey first: if the screen reads without colour, hierarchy is right; colour is added last, to support what spacing and weight already say.
- Ship the smallest useful version; don't draw what isn't built (no "attachments" placeholders).

**Hierarchy**
- One primary action per screen, solid. Secondary: `secondary` (light grey fill) or `outline`. Tertiary: `ghost` or a link. A destructive action that isn't the point of the screen is secondary or behind a menu; it turns big and red only in its own confirmation.
- Emphasise by de-emphasising: to make the active thing stand out, quieten its neighbours (muted text, no fill) rather than shouting louder.
- Size isn't the only lever: use weight (two weights: 400/500 for text, 600 for emphasis; never under 400 in UI) and colour (three text tones: foreground, muted, faint).
- On a coloured background never use grey text: pick a lighter or darker tint of that background's hue.
- Labels are a last resort: show `12 left in stock`, not `In stock: 12`; an email or a price needs no label. Where labels are needed (dense data), make them quiet — unless people scan for the label (settings, specs), then the label is the strong part.
- A section title is a label, not a headline: small and quiet; the content is the point. Semantic `h2` doesn't mean big.
- Icons are heavy: give them a muted colour beside text. A thin border that is too faint gets a heavier width, not a darker colour.

**Space and layout**
- Start with too much space and take it away. Dense layouts (tables, dashboards) are a deliberate choice, not the default.
- One spacing scale, no values in between: 4, 8, 12, 16, 24, 32, 48, 64, 96 px (Tailwind 1, 2, 3, 4, 6, 8, 12, 16, 24). Neighbouring values differ by at least a quarter.
- Group by space: more space around a group than within it (label close to its field, fields further apart; a heading closer to what follows than to what precedes).
- Don't fill the screen: give things the width they need (`max-w-*`), not the window's. A form is ~28–36rem; text is 45–75 characters (`max-w-prose`).
- Fixed widths for things with an ideal size (sidebars, cards), fluid for the content beside them. Shrink only below the max, never before.
- Don't scale everything together: small screens need headings to shrink faster than body text; small buttons tighter padding, large ones more generous.

**Text**
- One type scale, nothing between: 12, 14, 16, 18, 20, 24, 30, 36, 48 px (`text-xs` … `text-5xl`). px/rem, never em, for sizes.
- Line height falls as size rises: ~1.5 for body, 1.2–1.25 for headings, 1 for display; longer lines need more.
- Mixed sizes on one line align on the baseline (`items-baseline`), not the centre.
- Numbers in tables right-aligned and `tabular-nums`; long text left-aligned, never centred beyond two or three lines.
- Tighten big headings a little (`tracking-tight`); widen ALL-CAPS labels (`tracking-wide`).
- Not every link is coloured: in a UI of links, use weight or colour on hover; colour and underline are for links inside prose.

**Colour**
- Think in HSL (the theme's tokens already are). Greys are 8–10 steps, primaries and accents 5–10 each — defined once (the palette), never computed ad hoc.
- Light and dark ends of a scale need more saturation, or they look washed out; greys can lean warm or cool, consistently.
- Accessible and calm: rather than white text on a strong colour, use dark coloured text on a light tint of it (badges, alerts).
- Never colour alone: a state also has an icon or a word (the `*` and a label for required, an arrow for up/down).

**Depth**
- Light comes from above: raised things have a lighter top edge and a shadow below; wells are darker, with the shadow inside at the top.
- Shadows mean elevation — a fixed set of about five: controls `shadow-xs`, cards `shadow-sm`, menus and popovers `shadow-md`, dialogs `shadow-lg`. A dragged item lifts (bigger shadow); a pressed button sinks.
- A two-part shadow (large soft + small dark) reads best; the small dark part fades as elevation grows.
- Flat can still have depth: lighter reads closer, darker further; overlapping layers add depth.

**Images and user content**
- Don't scale icons up (put a small icon in a tinted shape) or down (redraw); screenshots at a smaller layout, not shrunk.
- User images in fixed boxes, `object-cover`; an inner shadow or translucent inner border keeps a light image from bleeding into the background.
- Text over images needs consistent contrast: an overlay, lower image contrast, or a soft glow.

**Finishing**
- Fewer borders: separate with space, a background change, or a subtle shadow before reaching for a line. Never border *and* background change *and* shadow on one thing.
- Supercharge defaults: icons for bullets, brand colour for checked states, a thin accent border to lift a bland card or an active item.
- Empty states are first impressions: say what it is, show the one action, hide the filters and tabs that do nothing yet.
- Think past the default shape of a component: a table cell can hold two lines of hierarchy, radio buttons can be selectable cards, a dropdown can have sections.

## Forms and list editors (learned from a relayout)

Before writing a form's markup, sketch its columns by role. From the Edit columns dialog, which the user rebuilt by hand (score 6.4 → 60.7 in `sluurp-look`):

1. **One column per role:** an icon gutter, a content column, and actions. Everything readable or typeable, "Add …" buttons included, starts on the content line, never in the icon gutter (`sluurp-look` reports a *column-miss*).
2. **State by convention:** a red `*` Toggle inside the field (tooltip "Required"), not a Switch with a "Required" label on every row.
3. **No repeated chrome:** controls on every row (move up/down, labels) are merged or shown on hover. The kind icon becomes the drag handle on hover, and arrow keys move it.
4. **Controls on what they change:** the toggle goes inside the input; the handle goes in the icon's slot.
5. **Rhythm follows content:** no empty line kept for symmetry, and the gap between groups is bigger than the gap within one.
6. **One clean right edge.**

Check the result on four qualities (uncluttered, balanced, equally spaced, harmonious), live: `(await import("/sluurp-measure.js")).quality("[role=dialog]")`. Or from a screenshot: `sluurp-look shot.png --score`. Both use the same rules. When the user corrects a layout with Relayout (Ctrl+Alt+Shift+R, saved to `.sluurp/relayouts/`), turn the before/after screenshots into a pair in `tests/look/` with a test in `crates/sluurp-look/tests/tuning.rs`.

## What Sluurp already does for you

- On touch screens every control is at least 44 px and inputs are 16 px
  (no iOS zoom); taps don't wait for a double tap (`ui/theme.css`).
- `prefers-reduced-motion` turns animation off everywhere.
- `Dialog` is a bottom sheet on phones (grabber, safe-area padding) and a
  centred card from `sm` up — don't build a separate mobile dialog.
- Apps set `viewport-fit=cover` and a `theme-color` matching the header, and
  pad the header with `env(safe-area-inset-top)`.
- Deleting something that can be recreated: do it at once and offer
  `notify(text, { undo })` (MikroSchool) instead of asking first.
- Records deleted through the API go to a **bin**: `delete` answers
  `{ bin }` and `sluurp.restore(bin)` puts back the record, its files, what
  cascaded and the references it cleared. Offer Undo, not a confirmation.
- **Touch gestures** from `sluurp/primitives`: `longPressMenus(document)`
  once per app (a long press opens a row's `…` menu), `swipeActions(front,
  actions)` for a list row's quick actions, `pullToRefresh(host, reload)`
  for a list that changes under you.
- **Large titles** on phones (MikroSchool's shell): the page's name big at
  the top, back in the header once it scrolls away. A page with its own big
  heading is left out.
- **Icon-only buttons** carry an `aria-label` and a `Tooltip`; the kit's
  `DropdownMenu` gives an icon-only trigger its label as a tooltip itself.
- Text cut short with `truncate`/`line-clamp` shows in full on hover once
  an app calls `truncationTooltips(document)` from the kit — only when it is
  actually cut.
- **Contrast** is measured, not guessed: text ≥ 4.5:1 on its real background
  (a translucent fill blended over the page) in light and dark.
- An element that recolours what is inside it (a page's accent) sets
  `data-scope="its-classes"`: the kit copies those classes and its custom
  properties onto menus, popovers and dialogs opened from within, which
  otherwise float outside it in the app's colours.
- **Menus are one row everywhere** — the kit's dropdown, context and
  menubar menus and any menu of an app's own: the app's sans at 13px
  (`text-[0.8125rem]`), 32px rows (`h-8`), 16px muted icons before every
  label, one icon family. A destructive item is red and `font-medium`; the
  row itself must not set `font-normal` (it would win over the medium) —
  set that on the menu's box. A menu closes on any action, or a redraw
  takes its anchor away and it jumps to the corner.
- Colour swatches carry no tooltip (the colour says what it is; the name
  stays in `aria-label`). A slider's knob stays inside its track, so it is
  as wide as what sits under it.
- **Harmony, measured.** Consistency, visual balance, equal paddings, equal
  spacing between things, vertical and horizontal alignment — always. Fields
  in a row are one height; a field's icon sits where its neighbours' do (the
  time field's clock left, as the date's calendar); what one control does on
  hover its neighbours do too; a group's band is in proportion to the header
  above and the rows below (13px text, 36px band between 14px text and 48px
  rows). Measure rather than eyeball: `const { measure, compare } = await
  import("/sluurp-measure.js")` in the page — `measure(el)` lists what is off
  (unequal padding or gaps, rows not on one line, fields of different
  heights, a child off centre) then sizes and gaps; `compare(selector)` puts
  the matches' sizes, paddings, fonts and radii side by side.
- Font sizes in `rem`, never `px`, so the reader's text size is honoured.
- A row that may overflow on a phone (tabs, chips) must start at its first
  item: `justify-content: safe center`, never plain centring.

## MikroSchool's look

- **Type:** Inter (vendored), 14 px body, 13 px menus and dense tables,
  semibold for titles only; numbers `tabular-nums`.
- **Colour:** warm stone neutrals (sand, paper, chalk) instead of grey;
  primary a deep earth brown (`--primary: 25 32% 24%`), light-earthy tints
  sparingly; cards white on a faintly warm canvas; the header is the
  brown bar with light text. Destructive red only for destruction.
- **Surfaces:** `rounded-xl border` cards and tables, `shadow-xs` at most,
  `bg-muted/50` for a quiet inset box (a wallet, payment instructions).
- **Spacing:** page content in `content()` (max-w-3xl reading, max-w-6xl
  lists), `gap-4 md:gap-6` between blocks, `gap-3` between form rows,
  generous padding inside documents (`p-6 sm:p-10`).
- **Header:** breadcrumb on the left (page › detail, the page name is the
  way back), the page's actions on the right as ghost icon buttons with
  tooltips and at most one filled button.
- **Sidebar:** sidebar-07; sections with pins and folders, drag to
  reorder, badges for unread counts, "…" on a heading only when hovered.
- **Documents** (an invoice, a page) read like paper: a white sheet, the
  sender and recipient at the top, sections nested by indentation, totals
  right-aligned, a muted recap at the foot; a PDF that matches it (pdfmake).
- **Empty states** are a sentence in a dashed box with the one action that
  fills it; loading is a skeleton of the content's shape.
- **Covers and tints:** a page's cover image may tint its header, accents
  and canvas; tables stay plain.


## Phone first (iPhone, 390px)

Every screen is checked at 390 × 844 before it is done. What has bitten:

- A CSS grid page column sized by its content lets one wide child (a table)
  stretch the whole page past the screen: give page grids
  `grid-cols-[minmax(0,1fr)]`. Check `document.documentElement.scrollWidth`
  equals the width.
- Tables become cards on a phone (`phone()` in page-view: first column as the
  heading, the rest as a named list); anything wide scrolls inside its card.
- The 44px touch rule must not stretch a checkbox, radio or switch: they keep
  their size and get an invisible hit area (`::after`, in `ui/theme.css`).
- Main places live in a bottom tab bar (`.ms-tabbar`), the rest behind More;
  any change of page closes the sidebar sheet.
- Titles wrap (`line-clamp-2`) rather than truncate; right-aligned blocks go
  left (`sm:text-right`); a large title is not repeated by an inner heading.
- A tab row too wide scrolls, fades at the edge with more, and shows the
  chosen tab (kit `Tabs` does this).

## Cursor

The hand (pointer) cursor is for links that read as links: in text, and text links in a header or footer. Anything that looks like a control keeps the arrow, as desktop apps do: buttons, tabs, toggles, menu items, sidebar menu rows (even when they are links), cards, icon buttons, table rows. Never add `cursor-pointer` to a control; give a link styled as a control `cursor: default`. The generated Tailwind base gives buttons no pointer (as Tailwind v4).
