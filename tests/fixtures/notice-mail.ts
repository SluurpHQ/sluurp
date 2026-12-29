/**
 * Mail each person the notices they left unread.
 *
 * The bell (notices.tsx) shows notices while the app is open. Somebody who
 * is not looking is reached by mail: every five minutes, the notices still
 * unread three minutes after they were written, and not mailed yet, go to
 * their person as one letter — four marks given at once are one message —
 * with a link to each. Then they are marked as mailed, so none goes twice.
 * Where the school has no mail set up, `ctx.mail` says so and nothing is
 * marked: they will go once it has.
 */

import type { Ctx } from "sluurp/server";
import type { Notice, User } from "../records.d.ts";

export const schedule = "*/5 * * * *";

/** How long a notice waits unread before it is mailed, in minutes. */
const GRACE = 3;

/** The letter's words, in the person's language. */
const WORDS: Record<string, { subject: (n: number) => string; intro: string; footer: string }> = {
  en: { subject: (n) => `${n} new in Springfield`, intro: "Waiting for you in Springfield:", footer: "Open Springfield to read them. Replies to this email are not read." },
  fr: { subject: (n) => `${n} nouveautés dans Springfield`, intro: "Ce qui vous attend dans Springfield :", footer: "Ouvrez Springfield pour les lire. Les réponses à ce message ne sont pas lues." },
  ro: { subject: (n) => `${n} noutăți în Springfield`, intro: "Te așteaptă în Springfield:", footer: "Deschide Springfield pentru a le citi. Răspunsurile la acest e-mail nu sunt citite." },
  de: { subject: (n) => `${n} Neues in Springfield`, intro: "In Springfield wartet auf Sie:", footer: "Öffnen Sie Springfield, um sie zu lesen. Antworten auf diese E-Mail werden nicht gelesen." },
};

export default async function (ctx: Ctx) {
  // The scheduler's clock, so a test can say what time it is.
  const now = typeof (ctx.body as { scheduled?: string })?.scheduled === "string" ? (ctx.body as { scheduled: string }).scheduled : new Date().toISOString();
  const before = new Date(Date.parse(now) - GRACE * 60 * 1000).toISOString();
  const waiting = ctx.collection<Notice>("notices")
    .list({ filter: `created_at <= "${before}"`, sort: "user,created_at", perPage: 1000 })
    .items.filter((n) => !n.read && !n.mailed);

  const byPerson = new Map<string, Notice[]>();
  for (const n of waiting) byPerson.set(n.user, [...(byPerson.get(n.user) ?? []), n]);

  let sent = 0;
  for (const [person, items] of byPerson) {
    let who: User & { email?: string; language?: string };
    try {
      who = ctx.collection<User & { email?: string; language?: string }>("users").getOne(person);
    } catch {
      continue;
    }
    if (!who.email) continue;
    const words = WORDS[who.language ?? ""] ?? WORDS.en;
    const lines = items.map((n) => [`- ${n.title}`, n.body ? `  ${n.body.split("\n")[0]}` : "", n.href ? `  ${ctx.link(n.href)}` : ""].filter(Boolean).join("\n"));
    const went = ctx.mail({
      to: who.email,
      subject: words.subject(items.length),
      text: `${words.intro}\n\n${lines.join("\n")}\n\n${words.footer}\n`,
    });
    // Not set up, or refused by the relay: left unmarked, to go next time.
    if (!went) continue;
    sent++;
    for (const n of items) ctx.collection<Notice>("notices").update(n.id, { mailed: now });
  }
  return { status: 200, body: { waiting: waiting.length, sent } };
}
