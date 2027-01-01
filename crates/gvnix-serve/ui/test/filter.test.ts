import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as m from "../src/filterModel.ts";
import en from "../src/lang/en.json" with { type: "json" };

const field = (name: string, kind: m.Kind, doc = ""): m.Field => ({ name, kind, doc, made: false });
const size = field("size", "number", "size in bytes");
const name = field("name", "text");
const mtime = field("mtime", "time");
const form: m.FormValue = (n) => (n === "min" ? { label: "Larger than", value: "100M" } : n === "limit" ? { label: "How many", value: "50" } : undefined);

test("a filter in words", () => {
  const root: m.Group = m.numbered({
    kind: "group",
    join: "all",
    items: [
      { kind: "cond", field: "size", op: "more", values: [{ param: "min" }] },
      { kind: "cond", field: "name", op: "contains", values: [{ text: "report" }], any_case: true },
      { kind: "cond", field: "mtime", op: "in_last", values: [{ number: "30d" }] },
      { kind: "cond", field: "name", op: "contains", values: [{ text: "" }] },
      {
        kind: "group",
        join: "none",
        items: [
          { kind: "cond", field: "ext(name)", op: "one_of", values: [{ text: "iso" }, { text: "zip" }] },
          { kind: "cond", field: "kind", op: "is", values: [{ text: "dir" }] },
        ],
      },
    ],
  });
  const f: m.Filter = { root, sort: [{ by: { field: "size", desc: true } }], limit: { param: "limit" } };
  assert.equal(
    m.sayFilter(f, [size, name, mtime], "find", form),
    "Size is more than 100 MiB, Name contains “report”, Modified in the last 30 days, and none of these (Type of file is “iso” or “zip” or Kind is folder); sorted by Size, largest first; at most 50.",
  );
  assert.equal(m.sayFilter({ root: { kind: "group", join: "any", items: [] }, sort: [], limit: null }, [], "find", form), "Everything.");
  assert.equal(m.sayMatches(1, 50), "1 result matches");
  assert.equal(m.sayMatches(1214, 50), "1,214 results match; the first 50 will be shown");
  assert.equal(m.sayMatches(20, 50), "20 results match");
});

test("unfinished parts are left out, and the server's place finds the right one", () => {
  const root = m.numbered<m.Group>({
    kind: "group",
    join: "all",
    items: [
      { kind: "cond", field: "name", op: "contains", values: [{ text: "" }] },
      { kind: "group", join: "any", items: [{ kind: "cond", field: "size", op: "more", values: [{ number: "" }] }] },
      { kind: "cond", field: "size", op: "more", values: [{ number: "5x" }] },
    ],
  });
  const r = m.ready(root);
  assert.equal(r.items.length, 1);
  assert.equal(m.at(r, [0]), root.items[2].id);
  assert.equal(m.at(r, []), root.id);
  assert.equal(m.at(r, [3]), undefined);
  assert.equal(m.change(root, root.items[1].id!, () => null).items.length, 2);
  assert.equal(m.change(root, root.id!, () => null).items.length, 0);
  assert.equal(m.depth(root, (root.items[1] as m.Group).items[0].id!), 2);
});

test("a condition takes the values that fit its field", () => {
  const c = m.newCond(name, "find");
  assert.deepEqual([c.op, c.values, c.any_case, c.unknown], ["contains", [{ text: "" }], true, true]);
  assert.equal(m.newCond(field("ext(name)", "text"), "find").op, "one_of");
  assert.deepEqual(m.newCond(mtime, "find").values, [{ number: "7d" }]);
  assert.deepEqual(m.newCond(field("kind", "text"), "find").values, [{ text: "file" }]);
  const typed = { ...c, values: [{ text: "x" }] };
  assert.deepEqual(m.shaped({ ...typed, op: "one_of" }, name, "find").values, [{ text: "x" }]);
  assert.deepEqual(m.shaped({ ...typed, field: "size" }, size, "find").values, [{ number: "" }]);
  assert.deepEqual(m.shaped({ ...typed, field: "mtime", op: "between" }, mtime, "find").values, [{ time: "" }, { time: "" }]);
  // the days of "in the last" do not become a date
  assert.deepEqual(m.shaped({ ...m.newCond(mtime, "find"), op: "since" }, mtime, "find").values, [{ time: "" }]);
  assert.deepEqual(m.unitsOf(size, "more"), m.SIZE_UNITS);
  assert.deepEqual(m.unitsOf(field("depth", "number", "levels"), "more"), []);
  for (const k of ["text", "number", "real", "time", "duration", "yes_no", "list"] as m.Kind[]) {
    for (const op of m.opsOf(field("x", k), false)) assert.ok(m.shaped({ kind: "cond", field: "x", op, values: [] }, field("x", k), "x").op === op);
  }
});

test("days, lists and numbers", () => {
  assert.equal(m.offsetOn("2026-01-01", 330), "+05:30");
  assert.equal(m.offsetOn("2026-01-01", -210), "-03:30");
  assert.equal(m.timeOf("2026-01-01", false, "+05:30"), "2026-01-01 00:00+05:30");
  assert.equal(m.timeOf("2026-01-03", true, "+05:30"), "2026-01-03 23:59:59.999999999+05:30");
  assert.equal(m.dayOf("2026-01-03 23:59:59.999999999+05:30", true, "+05:30"), "2026-01-03");
  assert.equal(m.dayOf("2026-01-01 00:00+00:00", false, "+05:30"), null);
  assert.equal(m.dayOf("2026-01-01", false), null);
  for (const v of [["iso", "zip"], ["a,b", "c\\d"], ["one two"]]) assert.deepEqual(m.splitList(m.joinList(v), "name"), v);
  assert.deepEqual(m.splitList(".iso, *.zip,, iso ", "ext(name)"), ["iso", "zip"]);
  assert.deepEqual(m.splitList("", "name"), []);
  assert.deepEqual(m.splitNumber("1.5M"), ["1.5", "M"]);
});

// the words of the icons: fileKind.test.ts
test("every text that is put together is there, and is used", () => {
  const keys = Object.keys(en);
  for (const op of m.OPS) for (const p of ["op", "say"]) assert.ok(keys.includes(`${p}.${op}`), `${p}.${op}`);
  const src = ["Filter.tsx", "filterModel.ts", "ItemForm.tsx", "ResultView.tsx"].map((f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8")).join("\n");
  const together = /^(op|say|field|choice|unit|join|wrong|icon|filter\.(up|down))\./;
  assert.deepEqual(keys.filter((k) => !together.test(k) && !src.includes(`"${k}"`)), []);
});
