import { tr } from "./i18n"

/** A cron schedule in words: `0 6 * * 1-5` is "Monday to Friday at 06:00". The expression itself when it says more than this reads. */
const DAYS = () => [tr("Sunday"), tr("Monday"), tr("Tuesday"), tr("Wednesday"), tr("Thursday"), tr("Friday"), tr("Saturday")];
const MONTHS = () => [tr("January"), tr("February"), tr("March"), tr("April"), tr("May"), tr("June"), tr("July"), tr("August"), tr("September"), tr("October"), tr("November"), tr("December")];

const num = (s: string) => /^\d+$/.test(s);
const pad = (n: string) => n.padStart(2, "0");
const list = (items: string[]) => (items.length < 2 ? items.join("") : `${items.slice(0, -1).join(", ")} ${tr("and")} ${items[items.length - 1]}`);

/** A field of names (days, months): `1-5` → "Monday to Friday", `1,3` → "Monday and Wednesday". */
const named = (field: string, names: string[], base = 0) => {
  const name = (v: string) => names[(Number(v) - base) % names.length] ?? v;
  const parts = field.split(",").map((p) => {
    const [a = "", b] = p.split("-");
    return b !== undefined ? tr("{0} to {1}", name(a), name(b)) : name(a);
  });
  return list(parts);
};

export function cronWords(expr: string): string {
  const f = expr.trim().split(/\s+/);
  if (f.length !== 5) return expr;
  const [min, hour, dom, mon, dow] = f as [string, string, string, string, string];
  // When in the day.
  let time: string;
  // At a time of day (not every few minutes): said with the days it is on.
  const atTime = num(min) && (num(hour) || /^[\d,]+$/.test(hour));
  if (num(min) && num(hour)) time = tr("at {0}", `${pad(hour)}:${pad(min)}`);
  else if (num(min) && hour === "*") time = min === "0" ? tr("every hour") : tr("every hour, {0} minutes past", min);
  else if (min.startsWith("*/") && hour === "*") time = tr("every {0} minutes", min.slice(2));
  else if (min === "*" && hour === "*") time = tr("every minute");
  else if (num(min) && hour.startsWith("*/")) time = tr("every {0} hours", hour.slice(2)) + (min === "0" ? "" : `, ${tr("{0} minutes past", min)}`);
  else if (num(min) && /^[\d,]+$/.test(hour)) time = tr("at {0}", list(hour.split(",").map((h) => `${pad(h)}:${pad(min)}`)));
  else return expr;
  // Which days.
  let days = "";
  if (dom === "*" && dow === "*") days = atTime ? tr("Every day") : "";
  else if (dom === "*" && /^[\d,-]+$/.test(dow)) days = dow === "1-5" ? tr("Weekdays") : dow === "0,6" || dow === "6,0" ? tr("Weekends") : (dow.includes("-") ? named(dow, DAYS()) : `${tr("Every")} ${named(dow, DAYS())}`);
  else if (dow === "*" && num(dom)) days = tr("On day {0} of the month", dom);
  else return expr;
  if (mon !== "*") {
    if (!/^[\d,-]+$/.test(mon)) return expr;
    days = `${days ? `${days}, ` : ""}${tr("in {0}", named(mon, MONTHS(), 1))}`;
  }
  const said = days ? `${days} ${time}` : time;
  return said.charAt(0).toUpperCase() + said.slice(1);
}
