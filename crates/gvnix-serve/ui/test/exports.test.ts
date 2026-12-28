import assert from "node:assert/strict";
import { test } from "node:test";
import { FORMATS, toExcelCsv, toHtml, toJson, toJsonLines, toMarkdown, toTsv } from "../src/exports.ts";

const cell = (v: unknown) => (v === null || v === undefined ? "" : String(v));
const cols = ["name", "size"];
const rows = [
  { name: 'a "b", c', size: 1, hidden: "x" },
  { name: "=cmd|x\ty\n", size: -5 },
  { name: "<i>|é", size: null },
];

test("JSON keeps types, order and only the shown columns", () => {
  assert.deepEqual(JSON.parse(toJson(cols, rows))[0], { name: 'a "b", c', size: 1 });
  const lines = toJsonLines(cols, rows).trimEnd().split("\n");
  assert.equal(lines.length, 3);
  assert.equal(lines[2], '{"name":"<i>|é","size":null}');
});

test("TSV has one line per row whatever a value holds", () => {
  assert.equal(toTsv(cols, rows, cell).split("\n").length, 5);
  assert.ok(toTsv(cols, rows, cell).includes("=cmd|x y \t-5\n"));
});

test("Excel gets no formula from a file's name, and numbers stay", () => {
  const s = toExcelCsv(cols, rows, cell);
  assert.ok(s.startsWith("\ufeffname,size\r\n"));
  assert.ok(s.includes("\"'=cmd|x\ty\n\",-5") || s.includes("'=cmd|x\ty"), s);
  assert.ok(!s.includes("'-5"));
});

test("Markdown and HTML escape what would be markup", () => {
  assert.ok(toMarkdown(cols, rows, cell).includes("| \\<i\\>\\|é |  |"));
  const h = toHtml(cols, rows, cell, "T & <x>");
  assert.ok(h.includes("<title>T &amp; &lt;x&gt;</title>") && h.includes("<td>&lt;i&gt;|é</td>"));
});

test("every format makes something", () => {
  for (const f of FORMATS) assert.ok(f.make(cols, rows, cell, "t").length > 10, f.id);
});
