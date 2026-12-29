/**
 * The chart language (`client/pages/chart-query.ts`): the sentence read,
 * said back, and run on rows. No server and no browser: the module imports
 * nothing, so Node runs it as it is, types stripped.
 *
 *     node --test tests/client/*.test.ts
 *
 * Labels a reader's locale words (months, weekdays) are not compared as text.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  expression,
  fieldsOf,
  ideasFor,
  isSentence,
  looksLikeIds,
  parseQuery,
  runQuery,
  sayQuery,
  shapesOf,
  yearOfMonths,
} from "../../client/pages/chart-query.ts";

type Row = Record<string, unknown>;
const run = (sentence: string, rows: Row[], names?: Map<string, string>) => runQuery(parseQuery(sentence), rows, names) as Row[];

const grades: Row[] = [
  { subject: "Maths", value: 8, student: "a", date: "2026-09-02", passed: true, tags: ["test"] },
  { subject: "Maths", value: 6, student: "b", date: "2026-09-15", passed: true, tags: [] },
  { subject: "Maths", value: 4, student: "a", date: "2026-10-01", passed: false, tags: ["test", "retake"] },
  { subject: "French", value: 9, student: "c", date: "2026-10-05", passed: true, tags: ["oral"] },
  { subject: "French", value: 7, student: "a", date: "2026-11-20", passed: true, tags: [] },
  { subject: "Art", value: 10, student: "b", date: "2026-11-21", passed: true, tags: [] },
];

// ---- reading ----

test("a sentence is told from JavaScript", () => {
  assert.ok(isSentence("count by status"));
  assert.ok(isSentence("  Mean value by subject"));
  assert.ok(isSentence("sum (a + b) / 2 by month of date"));
  assert.ok(!isSentence("rows.map(r => r.value)"));
  assert.ok(!isSentence("count; return 1"));
  assert.ok(!isSentence("const x = 1"));
  assert.ok(!isSentence("chart by status"));
});

test("the simplest sentence", () => {
  assert.deepEqual(parseQuery("count"), { measure: "count", by: [], where: [] });
  assert.deepEqual(parseQuery("count by status"), { measure: "count", by: [{ field: "status" }], where: [] });
});

test("after count and percent a word is the collection; after others, the field", () => {
  assert.deepEqual(parseQuery("count grades by subject"), { measure: "count", from: "grades", by: [{ field: "subject" }], where: [] });
  assert.equal(parseQuery("percent users by role").from, "users");
  const q = parseQuery("mean value from grades by subject");
  assert.equal(q.field, "value");
  assert.equal(q.from, "grades");
  // "from" said after the groupings, as people say it.
  assert.equal(parseQuery("mean value by subject from grades").from, "grades");
});

test("avg and average are mean", () => {
  assert.equal(parseQuery("avg value").measure, "mean");
  assert.equal(parseQuery("AVERAGE value").measure, "mean");
});

test("groupings: time, bins, a second as series", () => {
  assert.deepEqual(parseQuery("count by month of date").by, [{ field: "date", time: "month" }]);
  assert.deepEqual(parseQuery("count by weekday of date").by, [{ field: "date", time: "weekday" }]);
  assert.deepEqual(parseQuery("count by value every 0.5").by, [{ field: "value", every: 0.5 }]);
  assert.deepEqual(parseQuery("count by month of date and by status").by, [{ field: "date", time: "month" }, { field: "status" }]);
  assert.deepEqual(parseQuery("count by a and b").by, [{ field: "a" }, { field: "b" }]);
  // No more than two.
  assert.equal(parseQuery("count by a and by b and by c").by.length, 2);
});

test("conditions, each operator, quotes taken off", () => {
  const q = parseQuery(`count where a = 1 and b != x and c > 2 and d < 3 and e >= 4 and f <= 5 and roles has pupil and name = "Ann Lee"`);
  assert.deepEqual(q.where.map((c) => c.op), ["=", "!=", ">", "<", ">=", "<=", "has", "="]);
  assert.deepEqual(q.where.at(-1), { field: "name", op: "=", value: "Ann Lee" });
});

test("the endings, in any order", () => {
  const q = parseQuery("count by subject sorted top 5 cumulative rolling 3 as of 2026-06-30");
  assert.equal(q.top, 5);
  assert.equal(q.sorted, true);
  assert.equal(q.cumulative, true);
  assert.equal(q.rolling, 3);
  assert.equal(q.asOf, "2026-06-30");
  assert.equal(parseQuery("count as of 2026-06-30T17:00:00Z").asOf, "2026-06-30T17:00:00Z");
  assert.equal(parseQuery("count as of 2026-06-30T17:00:00+02:00").asOf, "2026-06-30T17:00:00+02:00");
});

test("values, against one field or two", () => {
  assert.deepEqual(parseQuery("values value against date where subject = Maths"), {
    measure: "values", field: "value", against: "date", by: [], where: [{ field: "subject", op: "=", value: "Maths" }],
  });
  const q = parseQuery("values value against x and y");
  assert.equal(q.against, "x");
  assert.equal(q.against2, "y");
  // "and by" is a grouping, not a second axis.
  assert.equal(parseQuery("values value against x by subject").against2, undefined);
});

test("an expression is a field", () => {
  assert.equal(parseQuery("sum (first_half + second_half) / 2 by month of date").field, "(first_half + second_half) / 2");
});

test("what is not understood says so, and what to try", () => {
  assert.throws(() => parseQuery("chart by status"), /Not understood.*Try: count by status/);
  assert.throws(() => parseQuery("mean by subject"), /mean of which field/);
  assert.throws(() => parseQuery("values by subject"), /values of which field/);
  assert.throws(() => parseQuery("count by month of"), /Not understood: "by month of"/);
  assert.throws(() => parseQuery("count where status"), /Not understood: "status"/);
  assert.throws(() => parseQuery("sum a % b"), /Fields, numbers/);
  assert.throws(() => parseQuery("sum (a + b"), /bracket is not closed/);
});

test("said back, a sentence reads the same", () => {
  for (const s of [
    "count",
    "count grades by subject",
    "mean value from grades by subject sorted",
    "count by class where roles has pupil",
    "percent by status",
    "distinct student by class",
    "median value by month of date",
    "count by value every 1",
    "count by month of date and by status",
    "count by subject top 5",
    "count by month of date cumulative",
    "mean value by week of date rolling 4",
    "sum (first_half + second_half) / 2 by month of date",
    "values value against date where subject = Mathematics",
    "values value against x and y",
    "mean value by subject as of 2026-06-30",
    `count where name = "Ann Lee"`,
  ]) {
    const q = parseQuery(s);
    assert.deepEqual(parseQuery(sayQuery(q)), q, s);
  }
  assert.equal(sayQuery(parseQuery("avg value from grades by subject")), "mean value from grades by subject");
});

// ---- expressions ----

test("expressions: precedence, brackets, unary minus, yes and no", () => {
  const row = { a: 2, b: 3, yes: true, no: false, text: "x", empty: "" };
  assert.equal(expression("a + b * 2")(row), 8);
  assert.equal(expression("(a + b) * 2")(row), 10);
  assert.equal(expression("a - b - 1")(row), -2);
  assert.equal(expression("a / b / 2")(row), 1 / 3);
  assert.equal(expression("-a + 5")(row), 3);
  assert.equal(expression("yes + no")(row), 1);
  assert.ok(Number.isNaN(expression("text")(row)));
  assert.ok(Number.isNaN(expression("empty")(row)));
  assert.ok(Number.isNaN(expression("missing + 1")(row)));
  assert.equal(expression("a.b")({ "a.b": 4 }), 4);
  assert.throws(() => expression("a +"));
  assert.throws(() => expression("a b"));
});

// ---- running ----

test("one number when not grouped", () => {
  assert.equal(runQuery(parseQuery("count"), grades), 6);
  assert.equal(runQuery(parseQuery("sum value"), grades), 44);
  assert.equal(runQuery(parseQuery("mean value"), grades), 7.33);
  assert.equal(runQuery(parseQuery("median value"), grades), 7.5);
  assert.equal(runQuery(parseQuery("min value"), grades), 4);
  assert.equal(runQuery(parseQuery("max value"), grades), 10);
  assert.equal(runQuery(parseQuery("distinct student"), grades), 3);
  assert.equal(runQuery(parseQuery("percent where subject = Maths"), grades), 100);
  assert.equal(runQuery(parseQuery("mean value where subject = Nothing"), grades), 0);
});

test("bands in their names' order; sorted, smallest first; sorted desc, largest first", () => {
  assert.deepEqual(run("count by subject", grades), [
    { label: "Art", value: 1 },
    { label: "French", value: 2 },
    { label: "Maths", value: 3 },
  ]);
  assert.deepEqual(run("count by subject sorted desc", grades).map((d) => d.label), ["Maths", "French", "Art"]);
  assert.deepEqual(run("count by subject sorted", grades).map((d) => d.label), ["Art", "French", "Maths"]);
  assert.deepEqual(run("percent by subject", grades).map((d) => d.value), [16.67, 33.33, 50]);
  assert.deepEqual(run("mean value by subject", grades).map((d) => d.value), [10, 8, 6]);
});

test("conditions: numbers as numbers, has as a part, lists by member, booleans", () => {
  assert.equal(runQuery(parseQuery("count where value >= 8"), grades), 3);
  assert.equal(runQuery(parseQuery("count where value > 10"), grades), 0);
  assert.equal(runQuery(parseQuery("count where subject has ren"), grades), 2);
  assert.equal(runQuery(parseQuery("count where tags = test"), grades), 2);
  assert.equal(runQuery(parseQuery("count where tags != test"), grades), 4);
  assert.equal(runQuery(parseQuery("count where passed = true"), grades), 5);
  assert.equal(runQuery(parseQuery("count where subject = Maths and student = a"), grades), 2);
});

test("a list's values each a band; yes and no; the empty left out", () => {
  assert.deepEqual(run("count by tags", grades), [
    { label: "oral", value: 1 },
    { label: "retake", value: 1 },
    { label: "test", value: 2 },
  ]);
  assert.deepEqual(run("count by passed", grades), [{ label: "no", value: 1 }, { label: "yes", value: 5 }]);
  assert.deepEqual(run("count by k", [{ k: "a" }, { k: "" }, {}]), [{ label: "a", value: 1 }]);
});

test("linked ids shown by name", () => {
  const names = new Map([["a", "Ann"], ["b", "Bob"], ["c", "Cleo"]]);
  assert.deepEqual(run("count by student", grades, names), [
    { label: "Ann", value: 3 },
    { label: "Bob", value: 2 },
    { label: "Cleo", value: 1 },
  ]);
});

test("a second grouping is series, each band all of them", () => {
  assert.deepEqual(run("count by subject and by passed", grades), [
    { label: "Art", no: 0, yes: 1 },
    { label: "French", no: 0, yes: 2 },
    { label: "Maths", no: 1, yes: 2 },
  ]);
});

test("bins: empty ones kept, ranges named, the unnumbered left out", () => {
  const rows = [{ v: 1 }, { v: 1.5 }, { v: 4 }, { v: "x" }, { v: null }];
  assert.deepEqual(run("count by v every 1", rows), [
    { label: "1", value: 2 },
    { label: "2", value: 0 },
    { label: "3", value: 0 },
    { label: "4", value: 1 },
  ]);
  assert.deepEqual(run("count by v every 2", rows).map((d) => d.label), ["0–2", "2–4", "4–6"]);
});

test("months: from the first with data to the last, and none after", () => {
  const out = runQuery({ ...parseQuery("count by month of date") }, grades, new Map(), 9) as Row[];
  assert.deepEqual(out.map((d) => d.value), [2, 2, 2]);
});

test("weekdays: Monday to Friday always there, a weekend day when there is one", () => {
  // 2026-09-21 is a Monday, 2026-09-26 a Saturday.
  const rows = [{ d: "2026-09-21" }, { d: "2026-09-28T08:00:00Z" }, { d: "2026-09-26" }];
  const out = run("count by weekday of d", rows);
  assert.equal(out.length, 6);
  assert.deepEqual(out.map((x) => x.value), [2, 0, 0, 0, 0, 1]);
});

test("weeks keyed by their Monday; years by the year", () => {
  const rows = [{ d: "2026-09-21" }, { d: "2026-09-27" }, { d: "2026-09-28" }, { d: "2027-01-04" }];
  assert.deepEqual(run("count by week of d", rows).map((x) => x.value), [2, 1, 1]);
  assert.deepEqual(run("count by year of d", rows), [{ label: "2026", value: 3 }, { label: "2027", value: 1 }]);
  assert.deepEqual(run("count by year of d", [{ d: "not a date" }]), []);
});

test("top n, the rest counted again as Other", () => {
  assert.deepEqual(run("count by subject top 1", grades), [
    { label: "Maths", value: 3 },
    { label: "Other", value: 3 },
  ]);
  // A mean of the rest is a mean of their rows, not of their means.
  assert.deepEqual(run("mean value by subject top 1", grades), [
    { label: "Art", value: 10 },
    { label: "Other", value: 6.8 },
  ]);
  // Nothing to fold: no Other.
  assert.equal(run("count by subject top 5", grades).length, 3);
});

test("cumulative and rolling, along the bands", () => {
  const rows = [{ k: 1 }, { k: 2 }, { k: 2 }, { k: 3 }, { k: 3 }, { k: 3 }];
  assert.deepEqual(run("count by k every 1 cumulative", rows).map((d) => d.value), [1, 3, 6]);
  assert.deepEqual(run("count by k every 1 rolling 2", rows).map((d) => d.value), [1, 1.5, 2.5]);
});

test("values: a list a group, in the groups' order", () => {
  assert.deepEqual(runQuery(parseQuery("values value by subject"), grades), {
    values: [
      { label: "Art", values: [10] },
      { label: "French", values: [9, 7] },
      { label: "Maths", values: [8, 6, 4] },
    ],
  });
  assert.deepEqual(runQuery(parseQuery("values value"), grades), { values: [{ label: "", values: [8, 6, 4, 9, 7, 10] }] });
  // Numbered groups in number order, not as words.
  const rows = [{ g: 10, v: 1 }, { g: 2, v: 2 }];
  assert.deepEqual((runQuery(parseQuery("values v by g"), rows) as { values: Row[] }).values.map((l) => l.label), ["2", "10"]);
});

test("values against a field: points, dates as days, the unplaced left out", () => {
  const rows = [
    { v: 1, d: "2026-09-02T10:00:00Z", s: "a" },
    { v: 2, d: "", s: "b" },
    { v: "x", d: "2026-09-03", s: "c" },
  ];
  assert.deepEqual(runQuery(parseQuery("values v against d by s"), rows), { points: [{ x: "2026-09-02", y: 1, group: "a" }] });
  assert.deepEqual(runQuery(parseQuery("values z against x and y"), [{ x: 1, y: true, z: 3 }]), {
    points: [{ x: 1, y: 1, z: 3, group: "" }],
  });
});

// ---- the rest ----

test("months run from the first found to the last, the app's year when there are none", () => {
  const now = new Date(2026, 9, 15); // October 2026
  // Nothing found: the year this month is in.
  const school = yearOfMonths([], 9, now);
  assert.equal(school[0], "2026-09");
  assert.equal(school.at(-1), "2027-08");
  const calendar = yearOfMonths([], 1, now);
  assert.deepEqual([calendar[0], calendar.at(-1)], ["2026-01", "2026-12"]);
  // Something found: first to last, the empty months between kept, none after.
  assert.deepEqual(yearOfMonths(["2025-09", "2025-12", "2026-09"], 9, now), [
    "2025-09", "2025-10", "2025-11", "2025-12", "2026-01", "2026-02", "2026-03",
    "2026-04", "2026-05", "2026-06", "2026-07", "2026-08", "2026-09",
  ]);
  assert.deepEqual(yearOfMonths(["2026-03"], 9, now), ["2026-03"]);
});

test("fields and shapes read from rows", () => {
  const rows = [
    { id: "x", created: "c", a: 1, d: "2026-01-01", s: "one", o: { k: 1 } },
    { id: "y", created: "c", a: 2, d: "2026-01-02", s: "two", o: { k: 2 } },
  ];
  assert.deepEqual(fieldsOf(rows), ["a", "d", "s", "o"]);
  assert.deepEqual(shapesOf(rows), { fields: ["a", "d", "s", "o"], date: ["d"], number: ["a"], few: ["s"] });
});

test("ideas are sentences that read", () => {
  const ideas = ideasFor(grades, "grades");
  assert.ok(ideas.length > 2 && ideas.length <= 6, String(ideas));
  for (const idea of ideas) assert.doesNotThrow(() => parseQuery(idea), idea);
  assert.ok(ideas.includes("count grades by month of date"), String(ideas));
  assert.deepEqual(ideasFor([]), ["count"]);
});

test("ids look like ids, words like words", () => {
  assert.ok(looksLikeIds(["abc123def456gh", "zz9900aabbccdd"]));
  assert.ok(!looksLikeIds(["Mathematics", "French"]));
  assert.ok(!looksLikeIds(["abcdefghijklmn"]));
  assert.ok(!looksLikeIds([]));
});

test("an empty month is a gap for a mean, and zero for a count", () => {
  const rows = [{ value: 6, date: "2026-06-10" }, { value: 8, date: "2026-08-12" }];
  const mean = runQuery(parseQuery("mean value by month of date"), rows) as { value: unknown }[];
  assert.deepEqual(mean.map((d) => d.value), [6, null, 8]);
  const count = runQuery(parseQuery("count by month of date"), rows) as { value: unknown }[];
  assert.deepEqual(count.map((d) => d.value), [1, 0, 1]);
});

test("sorted is smallest first, as a sort is; sorted desc the largest first", () => {
  assert.equal(parseQuery("count by subject sorted desc").descending, true);
  assert.equal(parseQuery("count by subject sorted descending").descending, true);
  assert.equal(parseQuery("count by subject sorted asc").descending, undefined);
  assert.equal(parseQuery("count by subject sorted").sorted, true);
  assert.equal(sayQuery(parseQuery("count by subject sorted descending")), "count by subject sorted desc");
});
