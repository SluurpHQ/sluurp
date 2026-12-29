# Designing sites and apps on Sluurp

What makes a page good, learned by building and critiquing real ones. Read it before designing; follow it unless the person asks otherwise. Kept up to date as more is learned.

## How to work

1. **Know the place first.** Who it is for, what they must find in five seconds (opening hours, prices, how to book), and what feeling it should give. A bakery is warm, an architect quiet, a kindergarten bright and safe, a clinic calm and plain.
2. **Build with the kit and auto layout.** `Styled` for the look, the marketing sections (`SiteNav`, `Section`, `SectionHead`, `Testimonials`, `Faq`, `SiteFooter`…), `Page` and `Block` for side by side, `Grid` for cards. No breakpoints: blocks say what they need (`min`, `ideal`, `role`).
3. **Measure, then look, at every width.** `measure_page` (390, 768, 1280) after each change: it lists every clash (text over text, controls over controls, spills, cut text, small targets and type, weak contrast). Then `look_at_page` to judge how it feels. Fix, and measure again until it says "No clashes found."
4. **Critique like a designer**, not a linter: the first two seconds (what draws the eye, is that right?), hierarchy, rhythm, consistency, and whether it looks like this place and no other.

## Pictures

- **Real photos, never grey boxes.** `find_photos {query}` searches Unsplash and shows the candidates as a numbered contact sheet; choose by eye, then `add_photo {id, name}` downloads the chosen one into the app (`/images/<name>.jpg`, its credit in `images/credits.json`). Credit "Photos from Unsplash" in the footer. (For a sketch, a photo can also be linked: `https://images.unsplash.com/photo-<id>?w=<width>&q=75&auto=format&fit=crop`.)
- **Search in the words of the picture you want, light included:** "croissant dark wood", "honey jar warm light", "children hands crayons". When a search drifts (garlic for cinnamon buns), use fewer, plainer words.
- **Look at every photo before using it**, at the size it will be shown: the contact sheet is for that. A search result's description is not enough, and the photo beside the one you meant may hold shrimp.
- **Check what a photo shows.** Its words and signs too: a photo reading "Seattle Ferry Terminal" for a project in Oslo is wrong.

### Photo quality

- **Cohesion, at two levels:**
  - *Across the site:* one family of light (bright and natural, or moody and low), one colour temperature, one grade. A dark, green photo among creamy ones looks like a mistake.
  - *Within a row or group* (cards side by side, a gallery): also the same framing, distance and angle, and the same kind of subject. Three group cards as three close-ups of children's hands at work read as a set; a whole toddler, hands from above and a view over a shoulder do not, even when each is a good photo.
  - *The hero* may differ in framing (it has its own role) but keeps the site's light and grade.
- **One grade over every photo pulls a set together:** a light shared filter such as `saturate-[.9] sepia-[.12]` (warm, soft) or `grayscale` with colour on hover (an architect's restraint). Choose the photos to match first; the grade only finishes the job.
- **Swap one photo, check the row again:** a replacement that is right on its own can break the set (darker, further away, more people). Look at the row as a whole after every change.
- Sharp where it matters, well exposed, not foggy or grey (a dull sky opening the page makes the whole site feel dull); no heavy filters, no visible watermarks, no stock-photo posing.
- The subject reads at the size shown: on a card 300px wide, one clear thing (a loaf, a jar of honey, a child's hands at work), not a busy scene.
- Room for the crop: what matters stays inside a 4/3, 1/1 or 4/5 crop, and inside a blob or a circle mask.
- Text over a photo only where the photo is calm (sky, grass, a wall), with a scrim; never over faces or detail.

### Appropriate for the place and its readers

- **Ask how a parent, a patient or a customer would read it, not how a photographer would.** Anything that could be mistaken for harm goes: red paint on a child's face reads as blood; raw meat on a kindergarten page, smoke near food, a needle on a clinic's homepage.
- **Children:** show them busy and content, at play or at work with their hands; prefer hands, backs and children absorbed in something over faces filling the frame. No adult bodies cropped oddly around them (legs, torsos), no messy or unsafe scenes, nothing a parent would not want shown of their own child.
- **People** fit the place's real audience and are shown with dignity; no stereotypes, no one in distress unless that is the subject.
- **Food** looks fresh and appetising: raw meat only where it is the product (a butcher, a farm's sausages), cooked or sliced when it is better shown that way.
- **Places and things** are the right kind: a library for a library, a terminal without another city's name on it, a farm that looks like the region it is in.
- Nothing brand-marked (logos, labels of other companies) unless it is the place's own.
- When in doubt, leave it out: a page with three right photos beats one with six where one is wrong.
- **One crop per role:** hero 4/5 or full bleed, product cards 4/3 or 5/4, people 1/1. `object-cover`, `loading="lazy"` below the fold, real `alt` (what it shows).
- **Cap a picture's height when it can stand alone:** a 4/5 photo beside text is fine, but on a tablet it wraps under the text at full width and becomes 900px tall. Add `max-h-[34rem]`.
- Images get a hairline inner outline (`outline outline-1 -outline-offset-1 outline-white/10`) on dark pages.

## Type

- **Pick faces for the place, never the default sans.** Install them from Fontsource (`bun add @fontsource-variable/<family>`) and import the package in the app's stylesheet. Set them on the style: `{ ...PRESETS.x, heading, body, figures?, weight, tracking }`.
- Pairings that worked:
  - Bakery: **Fraunces** (soft, warm serif) + **DM Sans**; prices in Fraunces italic; **Caveat** for one handwritten note.
  - Architecture: **Instrument Serif** (tall, quiet) + **Instrument Sans**; **IBM Plex Mono** for small drafting labels; big italic numerals over photos.
  - Kindergarten: **Fredoka** (round, friendly) + **Nunito**.
  - Organic farm: **Young Serif** (grocer's label) + **Karla**; Caveat for handwritten lines.
  - Clinic or app: **Figtree** throughout.
- **Numbers deserve a face:** prices, stats, times, "72 h". Mark them `data-figure`; they take the style's `figures` face (the heading's unless said) at its weight, with lining tabular figures.
- **Tracking follows the face:** a condensed serif (Instrument Serif) wants `tracking: 0`; tightening it makes words crowd. Heavy display sans can take -0.02em.
- A face with one weight (Instrument Serif, Young Serif) needs `weight: 400`, or the browser fakes a bold.
- Section headings and the hero title carry `data-display` to get the style's display size; a card's own heading stays card-sized.
- Small labels (eyebrows, kinds) at 12px minimum; spaced capitals in a mono face read as "drafting", in the body face as "label".

## Colour and contrast

- **Fix the scheme when the design depends on it:** `scheme: "light"` for a cream kindergarten or farm, `"dark"` for a moody bakery or studio. Otherwise the page follows the reader's device, and a cream band designed for dark text gets light text.
- **Brand colours on dark backgrounds need a lighter step:** a dark orange (#9f2d00) on near-black is 2.7:1; use orange-400. Accent text on white needs a darker step (#c2410c, not #f2613f).
- Text on photos sits on a gradient scrim (`from-black/85 via-black/50 to-transparent`, or a tinted one like `#1e2414`).
- One accent colour, used for actions and a few marks. Tinted pastel cards (one hue each) for a playful page; never more than six hues.

## Layout and rhythm

- **Sections breathe evenly:** the kit's Section padding (3rem to 4.5rem) gives about 100–140px between sections; more reads as empty, less as cramped.
- **Hero:** text and a picture side by side (`Page` + `Block role="main"` + `Block role="media" min="26rem"`), or one full-bleed photo with the text over its lower part. Buttons keep their own width past a phone.
- **Rows of label + value share one column:** use a grid with `grid-cols-[auto_1fr]` on the list and `col-span-2 grid grid-cols-subgrid` on each row, so "30 km" and "72 h" align their text.
- **An ideal width keeps content to its start beside other blocks** and centres it only when alone.
- **Cards:** photo on top, text below, price or number big; all cards in a row the same height (`h-full`).
- **A set of the same kind of thing is a grid, its label above it:** four starting points, four plans, four links are an even grid (`grid grid-cols-2 sm:grid-cols-4`, each the same width), not a wrapping row with the label as its first item, where the wrapped ones fall under the label and the row ends ragged.
- Small eyebrows over section titles follow the style's corners (pill when round, square when Swiss).
- **A page never scrolls sideways:** a grid's flexible column is `minmax(0,1fr)`, not `1fr` (which grows to its widest child: a row of tabs, a table); a table wider than its room scrolls in a box of its own (`overflow-x-auto` around it). Check at 390px.
- **Layout follows the room, never the device:** a foldable phone (iPhone Duo) or a resized window changes shape while the page is open. Decide from the space you have (media and container queries, an element's own size), never from `screen.width`, orientation or the user agent, and measure again on every change; check from 320px to a wide desktop, in both directions. A photo set to fill (`object-cover`) crops more on a wide room: give it a focal point (`object-position`) or let it fit.

## Flourishes (a dash, not a pile)

Pick two or three that suit the place:
- **Paper grain** over the page: an SVG `feTurbulence` noise as a fixed overlay at 5–7% opacity, `mix-blend-overlay` (dark) or `multiply` (light).
- **A hand-drawn stroke** under one word of the headline (SVG path, round caps, accent colour). A crayon squiggle for children.
- **A round seal or stamp** with words on a circular `textPath` ("Baked daily · Brussels", "Certified organic · Since 1987"), slowly turning if playful, still if serious.
- **A tilted band** of words running past (`-rotate-2`, a CSS keyframe `translateX(-50%)` over a doubled line), clipped with `overflow-x-clip` so it never widens the page.
- **Tilted photo prints** (white frame, soft shadow, ±1–2°) for warmth; a **blob-shaped** photo for children.
- **Price tags** in kraft paper (tan, grain, slight rotation) on product photos.
- **Drafting grid** (1px lines every 24px, masked to fade) behind an architect's hero.
- **Botanical sprigs** (SVG stems with leaves) for farms and gardens.
- **Wavy section edges** between colour bands.
- Every animation stops under `motion-reduce`.

## Techniques from the best-liked work

From a collection of 1,516 popular Dribbble shots (designer-eye's data), measured and looked at.

**What the best-liked quarter does more than the least-liked** (measured, top vs bottom quarter by likes):
- **One thing dominates** (+31%): a single focal element (a huge headline, one photo, one product) clearly bigger than everything else. No rivals.
- **More empty space** (+30%) and **emptier margins** (+21%): the content breathes and the edges stay quiet.
- **Fewer colours** (−25%): a neutral ground and one accent, sometimes two.
- **Less clutter** (−23% edges): fewer borders, dividers, icons and small bits; soft fills instead of outlines.
- **Contrast of density** (+17%): a dense area (a grid of cards, a block of figures) beside an airy one, not the same medium density everywhere.
- **Less text** (−11%): fewer lines, bigger.

**Techniques seen again and again:**
- **A two-tone headline:** the first line in ink, its continuation in a lighter grey ("Think, plan, and track / all in one place").
- **A word set apart inside the headline:** one word in an italic or script face, or in the accent colour ("the best place to *learn* and *play*"); or a small picture pill inline between words ("Find [photo] seminars, trainings [&] trainers").
- **Display type at the limit:** a headline so big it is cropped by the edge or runs behind a photo; huge outlined or solid words as a backdrop.
- **Floating fragments of the product** around a centred hero: small UI cards, a sticky note, app icons, a chart, each slightly rotated with a soft shadow, as if the product spilled out.
- **Big figures with small labels:** "+250k", "1.45M", "40–189 bpm", "2,589 kcal": the number large, the unit and label small and quiet beside or below it.
- **Bento grids of rounded tiles:** one large tile and several small ones, each a different kind (photo, figure, chart, quote), on one neutral ground; pastel tints per tile for a friendly product.
- **Photos cut into shapes:** tall pills, circles, arches, tiles with one rounded corner; often layered with a coloured disc or blob behind.
- **A round arrow button** (↗ in a circle) as the affordance on cards and CTAs; a play button in a circle for video.
- **Numbered lists with thin rules** (01, 02…), the number small and mono or large and light.
- **Running bands** of repeated words ("Discuss your ideas · Discuss your ideas"), solid accent colour, edge to edge.
- **One saturated colour for a whole section** (lime on black, orange as a full-bleed band, purple panels), the rest neutral.
- **Apps:** big rounded corners (24–32px), cards tinted one pastel per category, pill segmented controls, a floating bottom bar with one round central action, figures large at the top of each screen, and one bold colour per screen.

Use them as a vocabulary, not a checklist: two or three per page, the ones that suit the place.

## Studied one by one: how the best shots are made

Read closely, shot by shot (ChronoTask, WeStud, Videaste, WonderKids, SHOCK, Carty; a travel app, a dark finance app, a self-care app, a furniture store). What they do, as recipes.

### Composition beyond the grid

They are not on a grid, and still nothing looks placed by chance. The order comes from these:
- **An orbit around one centre** (ChronoTask, WonderKids): the headline and its button down the middle; four to six fragments on an imaginary oval around it. Balanced on the diagonals (the biggest top-left answers the biggest bottom-right), sizes in three steps (one large, two medium, two small), tilts alternating in sign (−8°, +5°, −3°…), and some cropped by the panel's edge so the scene seems to continue.
- **A ground line** (WeStud's characters, product shots): things of different heights standing on one shared baseline, overlapping each other by a fifth to a third of their width, the tallest at the back.
- **A mosaic with one big corner** (SHOCK): tiles in columns, each rounded strongly on one corner only, so they interlock like a puzzle.
- **Something that crosses a boundary** ties two regions together: a circle sitting across two tiles, a sofa breaking out of its colour panel, a badge sitting on the edge between a dark hero and the light page. Every strong page has one.
- **Shaped boundaries:** a section edge with a tab or a bulge holding a badge (Carty), a wave, an image with notches cut out to cradle its round buttons (Videaste).
- **Peeking stacks:** a card with two more behind it, each offset 8–12px and a little smaller: it says "there are more" without a carousel.
- **Lines that connect:** a thin line from a circle down to its caption, a curly arrow from a photo to the headline: they lead the eye where the layout cannot.
- **Edges that bleed:** carousels cut by the screen's edge, giant words cropped by their section, fragments half outside the panel. A page that ends exactly at every edge feels static.

### Depth, shading and shadows

Depth comes from light, not lines. Recipes, in CSS:
- **A floating tile** (an app icon, a white card): `background: linear-gradient(#fff, #f5f5f5); border: 1px solid rgb(0 0 0 / .05); box-shadow: inset 0 1px 0 rgb(255 255 255 / .9), 0 1px 2px rgb(0 0 0 / .06), 0 10px 24px -8px rgb(0 0 0 / .14), 0 28px 48px -16px rgb(0 0 0 / .12)`: a tight contact shadow plus a wide soft one, a light rim on top.
- **A coloured glow** under a coloured button or card: the shadow in its own colour, `0 16px 32px -12px color-mix(in oklab, <colour> 55%, transparent)`.
- **Glass** over a photo or dark ground: `background: rgb(255 255 255 / .14); backdrop-filter: blur(16px) saturate(1.4); border: 1px solid rgb(255 255 255 / .25)`.
- **Thickness** (the finance app's cards): the same shape repeated two or three times underneath, each 6–8px lower and fainter, as a stack of plates.
- **Depth of field:** decorations in front of the subject blurred (`filter: blur(6px)`), the subject sharp. It reads as a photograph of real objects.
- **Shaded shapes** (Videaste's fan of capsules): `linear-gradient(to bottom, #fff, #d4d4d4)` with an inner shadow on the dark side, `inset -6px -8px 14px rgb(0 0 0 / .12)`, and a soft drop shadow. Light comes from the top left on every object on the page.
- **Iridescent surfaces** (Carty's cards): a multi-stop gradient (cyan, white, magenta, orange), a light diagonal sheen, and a fine grain over it.
- **Faint backgrounds:** a dot grid at 4–6% on the hero panel, concentric lines at 4% on a dark section, a giant ghost numeral ("01") at 5% behind a section title. Felt, not seen.

### Spacing, measured

- **A frame inside a frame:** the page sits on a slightly darker ground, the content in a large rounded panel with 32–48px around it; an inner panel inset by 8px (WeStud's form) keeps corners concentric (outer radius = inner radius + gap).
- **Radii are large and few:** 24–32px on cards, 40–48px on panels, full pills on buttons and chips; nested ones subtract the padding.
- **Rhythm down a hero:** icon → headline 40px, headline → lead 24–32px, lead → button 32px. The lead is short (one line, 60 characters at most).
- **Within a group tight, between groups wide:** label to value 4–8px, card to card 16–24px, section to section 96–140px.
- **Nested controls align by padding:** a round button inside a pill sits 4–6px from its edges, its radius the pill's minus that gap.

### Illustration

- **Geometric characters** (WeStud): three to five primitive shapes (a tall rectangle, a half disc, a capsule, a block) as characters, flat colours with no outline and no shading, standing on one ground line, overlapping. Faces minimal and off-centre so they look somewhere: two dots or two ringed eyes, a line for a nose, a small smile; one feature breaking out of the silhouette (a beak line) for wit. Four colours at most, on a light neutral.
- **One-line drawings** (self-care app): a single loose black line drawing a face (hair loop, eyes, nose hook, smile) over a flat pastel circle; the line overshoots the shape. The mood is in the line: closed arcs for calm eyes, a curve up for joy.
- **Cut-out photos on shapes** (WonderKids, Carty): a person or object without its background, over a coloured blob, pill or circle, partly breaking out of it.
- **Small marks** that fill a page with care: four-point sparkles, concentric rings, dot grids, squiggles, curly arrows, scalloped badges, round text badges, crosshair registration marks. Two or three kinds per page, in the accent colour or the ink.
- **3D objects** (the sofa, chrome blobs): one hero object, lit from the top left, with a soft shadow, sometimes crossing a boundary.
- Generate them with `illustrate` (characters, faces, blobs, sparkles, rings, dots, squiggles, scallops, capsule fans), seeded so the same seed draws the same picture, in the page's colours.

### Interface details that make them feel finished

- **Two-tone headlines** and a **lead under 60 characters**; **one primary button**, the secondary as text or an outline.
- **Underlined text links** with the underline offset below the letters (`underline-offset-4`).
- **Chips:** the active one filled dark, the others white with a soft shadow; ratings in an outline pill with a star.
- **Floating bars:** a dark pill tab bar with the active item in a white circle; a floating toolbar pill whose main action is a darker round button at its end.
- **Photo cards** darken toward the bottom (`linear-gradient(to top, rgb(0 0 0 / .65), transparent 55%)`) so white text reads; the action is a round white button in the corner.
- **One element of N highlighted:** a row of pale tiles with one dark, coloured one; a list with one open row.
- **Brand in small touches:** a mascot face, a signature over a photo, a pushpin on a note, a handwritten line.

## Words

- Write as the place speaks: "Bread worth getting up for", not "Welcome to our website".
- Say what people come for, near the top: hours, prices, address, how to order or book.
- Buttons start with a verb and say what happens: "Book a visit", "Order a box", "See today's bread".

## Critique

Tools first, then judgement: never critique from memory of what a page "probably" looks like. `measure_page` for the facts, `look_at_page` at 390 and 1280 for the feel, then say what is wrong, fix it, and measure again.

**The two seconds.** What draws the eye first, and is that right? What does it feel like, and does it match the place? Is the purpose (what this is, what to do next) clear without reading?

**Usability.** Can people do what they came for (find the hours, see a price, book)? Is the next step obvious? Are there steps that could go?

**Hierarchy.** One clear reading order; one primary action per section; headings in order (h1, then h2…); the important thing biggest, not the decoration.

**Consistency.** Spacing from one scale; the same kind of thing looks the same everywhere (cards, eyebrows, buttons); neighbours alike in padding and height.

**Accessibility.** Contrast measured on what is really behind the text (4.5:1, 3:1 for large); tap targets 24px at least (44 on touch); text 12px at least; status never by colour alone.

Write findings as: what is wrong, why it matters, the fix. Order them by harm. Say what works too, briefly.

### Interface rules the numbers do not catch

*Details*
- Nested rounded corners are concentric: outer radius = inner radius + the padding between.
- Align optically, not geometrically (an icon in a circle, a play triangle, text beside an icon).
- Depth from a soft layered shadow rather than a border where a surface floats.
- An icon's stroke matches the weight of the text beside it.

*Motion*
- Things grow from what opened them (`transform-origin` at the trigger).
- Menus opened often appear at once; only closing animates. Exits subtler than entrances.
- Name the properties a transition animates; never `transition: all`.
- A pressed button shrinks a little (scale 0.97, about 200 ms).
- Entrances in small staggered groups; nothing animates on load unless that is the point.
- Hover colours instant; everything respects `prefers-reduced-motion`.

*Type*
- `.woff2` only; `tabular-nums` for prices, times, counters and tables.
- Long text 60–75 characters a line; `text-wrap: balance` on headings, `pretty` on short leads.
- Labels and badges do not wrap; long words, links and IDs break.
- Real punctuation: curly quotes, en dash for ranges (9:00 – 18:30), ellipsis character.
- Text cut with an ellipsis can be read in full somewhere.

*Colour*
- Every colour has a job (page, surface, border, text, accent); the accent never doubles as body text.
- Dark mode is its own palette, not an inversion.

*Accessibility*
- `<button>` for actions, `<a href>` for places; a visible `:focus-visible` ring.
- Icon-only buttons have an `aria-label`; decorative pictures `alt=""` and `aria-hidden`.
- Every input has a visible label and the right `type`.
- Hover styles only where hovering exists (`@media (hover: hover)`).
- Decorative overlays (grain, glows) have `pointer-events: none`.

*Layout*
- Space between groups at least twice the space within a group.
- Headings reached by a link clear sticky headers (`scroll-margin-top`).
- No layout shift on hover; truncate rather than scroll; the first frame already finished.

*Words*
- Buttons start with a verb and say what happens; confirmations name the action ("Delete project", not "OK").
- An empty view says what belongs there and offers one action.
- Address the reader as "you"; sentence case everywhere.

### Mistakes caught in real critiques

- A grey box where a picture should be: the page has no image and feels unfinished.
- A kindergarten with photos that did not belong together (a dark close-up, adult legs around toddlers, a girl with red paint on her face that read as blood): replaced by one bright, calm set of children at play, chosen from a contact sheet. Then the row still did not hold together (a whole toddler, hands from above, a darker garden): it became three close-ups of children's hands at work, with one warm grade. A swap to two older children further away broke it again, and was undone.
- Buttons stretched into wide bars on desktop: they should keep their own width past a phone.
- About 190px of air between sections: the page reads as empty. Keep the kit's rhythm.
- A white CTA card on a dark page: it reads as another site. Use the brand colour.
- A card's `h2` inheriting the display size: only section headings get `data-display`.
- Content centred inside a wide block beside an aside: it floats; keep it to its start.
- A handwritten note placed where it collides with the buttons on a phone.
- Rows of "72 h" / "30 km" whose text columns do not line up: share one column (subgrid).
- Dates shown raw (`1972-01-30T00:00:00Z`): format them (`date()` from the views).
- A palette that turns dark on a dark-mode device, putting light text on a cream band: fix the scheme.
- A full-bleed hero box with its own side margins sat off-centre: put the margins on a wrapper, `mx-auto max-w-6xl` on the box.
- `place-content-end` pushed hero text right as well as down: use `content-end justify-items-start`.
- A foggy, grey photo opening the page: pick one with light and colour; keep the scrim to the bottom half.
- Six cards as four plus two orphans: give `Grid` a `min` that makes rows of three (19rem in a 72rem page).
- A drawing (a sprig, a stamp) behind text on a phone: the measure only sees text over text, so look at 390px for decorations too.
- A page's own `<section>` is not the kit's: only `Section` (`data-section`) takes the style's padding and gap.
- Ten principles in four columns left two empty cells that showed as a grey block: give a fixed set a column count that divides it (10 → 2 or 5), and start each cell's content at the top (`content-start`) so one-line and two-line cells align.
- Greys written as `text-[#hex]/60` render lighter than they look in the code: small text needs about 75% to reach 4.5:1; let `measure_page` decide.
- Floating fragments around a card covered its title and its amounts: they may cross the card's edge only over a picture or padding, never over text. `measure_page` catches it as text over text.
- Small scalloped badges around the day's times made the times small: a decoration must not shrink the figure it decorates; keep figures big.
- A photo that is right alone can be wrong in its place: a vegetable box with a bowl of shrimp beside it, picked by the id next to the one meant.

## Before calling it done

- `measure_page` says "No clashes found" at 390, 768 and 1280.
- `look_at_page` at the same widths: nothing looks accidental, the eye lands on the right thing first, and the page looks like this place and no other.
