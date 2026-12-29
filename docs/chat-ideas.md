# Chat: what is worth taking from Mouflon

Notes from reading [da-z/mouflon](https://github.com/da-z/mouflon) — a
Messenger-shaped client over AT Protocol — against what an app's chat built
on Sluurp's conversations (`src/conversations.rs`, `/api/conversations/…`) already do.

Mouflon has no backend of its own for messages: it writes conventions into
the message text (`$mfl:reply:`, `$mfl:pin:`, `$mfl:sticker:`) because the
protocol underneath it will not hold anything else. Sluurp owns its server,
so most of these are a column rather than a convention — which is the main
thing to keep in mind while copying: **take the behaviour, not the
workaround.**

## Already done here

Bubbles measured to their longest line (`@chenglou/pretext`, `shrinkwrap.ts`
— taken from mouflon's `use-shrinkwrap.ts`), a composer with one `+` menu,
emoji, attachments, end-to-end encrypted files with a per-file key in a
link's `#`, presence, typing, unread counts, a room list that resizes to a
rail, adding and removing people, archive and bin.

## Worth doing, roughly in order

### 1. Reply to a message
Mouflon: swipe left on a phone, a reply button on hover, and the quoted line
above the composer. Ours: `Message.reply_to` **already exists** on the
server and in `say(body, { replyTo })` — nothing to add but the UI: the
quoted line in the composer, a tap on the quote scrolling to the original,
and the original's own line above the bubble. The cheapest large win here.

### 2. Reactions
Mouflon keeps them in the protocol's own reaction field; we would want a
small table (`conversation`, `message`, `member`, `emoji`) or a JSON column,
plus a `reacted` event on the socket so a room updates live. The list view
then says "Edna reacted 👍 to …" as its last line, which is where mouflon
puts it too.

### 3. A message's own menu
Copy text, forward, pin, delete for me, delete for everyone (author only).
Two of these are notes we have already taken: there is **no delete-message
endpoint** (see the session where a test message had to be removed with
sqlite3), and a bin with an Undo is the shape the rest of the app uses.
Forwarding is a picker over rooms plus a `say` in the chosen one.

### 4. Pinned messages
One pinned message per room, shown as a bar under the header that scrolls to
it. A column on the conversation, not a convention in the text.

### 5. Drafts per room
Mouflon keeps a draft per conversation and shows **Draft:** in the list, in
orange, where the last message would be. We keep drafts for mail already
(sealed to their writer); the chat throws its draft away when you leave the
room. Same mechanism, per room, and the list line says so.

### 6. Search within a conversation
`convo-search-panel.tsx`: a panel over the transcript, matches highlighted,
next/previous. Ours is harder and more interesting because the transcript is
encrypted: `e2e.search` already indexes what this browser has opened, so the
panel searches *what you have read*, and says so.

### 7. The room's own panel
`convo-info-panel.tsx` + `media-files-panel.tsx`: who is in it, the files
sent in it, the links sent in it, mute, archive, leave. We have the people in
a menu; the files and links are a query over the messages we already hold
(`attachmentsIn`), and a "Media" tab is mostly free once the panel exists.

### 8. Link previews
Paste a URL, fetch its OpenGraph card, send it as part of the message. Note
the privacy line we drew for page covers: **the fetch must happen on our
server, not in the reader's browser**, or every reader's IP goes to whoever
was linked. A server function fetching OG data with a timeout and a cache,
and the card stored with the message.

### 9. Stickers and GIFs
Mouflon ships a generated sticker pack and a GIF picker. For a school, the
sticker pack is plausible and the GIF search is a third-party API and a
tracking question — a school's drive of shared images would be the local
answer.

### 10. Emoticon substitution and paste-to-send
`:)` → 🙂 as you type (from emoji-mart's own table), and pasting an image
into the composer attaching it. Both are small and both are the kind of
thing people notice.

### 11. Read receipts
Mouflon shows a small avatar under the last message the other person has
read. We keep `read_through` per member already — this is a render, not a
feature.

### 12. Message requests
A separate view for conversations from people you do not know, so a school
could hold "parent writes to a teacher for the first time" there. Needs a
policy decision before any code.

## Deliberately not taking

- `$mfl:`-prefixed conventions in message text. We have columns.
- The per-file HMAC in the URL: our links are a token row (`_e2e_links`)
  checked against the caller, which is stronger and already written.
- A separate file service. Files are records here, with quotas and rules.

## One thing mouflon does better that is not a feature

The composer and the bubbles are laid out to the pixel: one round `+`, a pill
that grows to a few lines and stops, the send turning into a thumbs-up when
there is nothing to send, and every bubble measured. It reads as finished
because nothing in it is left to the browser's defaults. That is worth
copying as an attitude, not as a component.
