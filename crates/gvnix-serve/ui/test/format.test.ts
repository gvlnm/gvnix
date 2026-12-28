// node --test test/   (Node runs TypeScript directly; no test framework needed)
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  compareValues,
  formatValue,
  humanBytes,
  humanDuration,
  humanTime,
  kindOf,
  madeKinds,
  previewArgv,
  quoteWord,
  showCommand,
  splitCommand,
  summarizeStderr,
  parseExamples,
  filterExamples,
  lightOf,
  runSummary,
  toCsv,
} from "../src/format.ts";
import { addColumns, lineSplitter } from "../src/ndjson.ts";
import { formValues, ownCopy, slug, suggestedName } from "../src/snippetCopy.ts";

test("kinds from the schema", () => {
  assert.equal(kindOf("size", { name: "size", type: "U64", doc: "size in bytes" }), "bytes");
  assert.equal(kindOf("used", { name: "used", type: "I64", doc: "bytes, signed: the row's used" }), "bytes");
  assert.equal(kindOf("blocks", { name: "blocks", type: "U64", doc: "allocated 1K blocks (GNU -s units)" }), "int");
  assert.equal(kindOf("pid", { name: "pid", type: "U64", doc: "process id" }), "int");
  assert.equal(kindOf("use_pct", { name: "use_pct", type: "U64", doc: "percentage" }), "pct");
  assert.equal(kindOf("pcpu"), "pct");
  assert.equal(kindOf("mtime", { name: "mtime", type: "Time" }), "time");
  assert.equal(kindOf("cputime", { name: "cputime", type: "Dur" }), "dur");
  assert.equal(kindOf("mode", { name: "mode", type: "Mode" }), "mode");
  assert.equal(kindOf("x"), "text");
});

test("columns that a query makes keep the kind of their field", () => {
  const f = new Map([
    ["rss", { name: "rss", type: "U64", doc: "resident memory in bytes" }],
    ["size", { name: "size", type: "U64", doc: "size in bytes" }],
    ["mtime", { name: "mtime", type: "Time" }],
  ]);
  const kinds = (sql: string) => Object.fromEntries(madeKinds(["ps", "-e", "--sql", sql], f));
  assert.deepEqual(kinds("SELECT comm AS program, count(*) AS processes, sum(rss) AS memory GROUP BY comm"), { processes: "int", memory: "bytes" });
  assert.deepEqual(kinds("SELECT count(DISTINCT kind) as size, Max( mtime ) AS newest"), { size: "int", newest: "time" });
  assert.deepEqual(kinds("SELECT path, 'sum(size) AS note' AS x, sum(nothing) AS y"), {});
  assert.deepEqual(Object.fromEntries(madeKinds(["ls", "--sql=SELECT avg(size) AS mean"], f)), { mean: "bytes" });
  assert.deepEqual(madeKinds(["ls", "--sql"], f).size + madeKinds(["ls"], f).size, 0);
});

test("sizes", () => {
  assert.equal(humanBytes(0), "0 B");
  assert.equal(humanBytes(1023), "1023 B");
  assert.equal(humanBytes(1536), "1.5 KiB");
  assert.equal(humanBytes(451686014976), "420.7 GiB");
  assert.equal(humanBytes(-2048), "-2.0 KiB");
});

test("durations", () => {
  assert.equal(humanDuration(250e6), "250 ms");
  assert.equal(humanDuration(3723e9), "1h 2m 3s");
  assert.equal(humanDuration(65e9), "1m 5s");
  assert.equal(humanDuration(4e9), "4s");
  assert.equal(humanDuration((2 * 86400 + 3 * 3600 + 4 * 60) * 1e9), "2d 3h 4m");
});

test("times are local date and time", () => {
  const ns = new Date(2025, 2, 1, 14, 5, 9).getTime() * 1e6;
  assert.equal(humanTime(ns), "2025-03-01 14:05");
});

test("cells", () => {
  assert.equal(formatValue(493, "mode"), "0755");
  assert.equal(formatValue(0o100644, "mode"), "0644");
  assert.equal(formatValue(12.0404, "pct"), "12.0 %");
  assert.equal(formatValue(95, "pct"), "95 %");
  assert.equal(formatValue(2.666, "float"), "2.67");
  assert.equal(formatValue(null, "bytes"), "");
  assert.equal(formatValue(["a", "b c"], "list"), "a b c");
  assert.equal(formatValue(42, "int"), "42");
});

test("sorting by the raw value, empty last", () => {
  const v = [10, null, 2, 300].sort(compareValues);
  assert.deepEqual(v, [2, 10, 300, null]);
  assert.deepEqual(["file10", "file2", "File1"].sort(compareValues), ["File1", "file2", "file10"]);
});

test("command preview mirrors the server's filling", () => {
  const argv = ["find", "{path}", "-type", "f", "--sql", "WHERE size > {min} ORDER BY size DESC LIMIT {limit}"];
  const params = [
    { name: "path", type: "path", default: "~" },
    { name: "min", type: "size", default: "10M" },
    { name: "limit", type: "int", default: 50 },
  ];
  assert.deepEqual(previewArgv(argv, params, {}), ["find", "~", "-type", "f", "--sql", "WHERE size > 10M ORDER BY size DESC LIMIT 50"]);
  assert.deepEqual(previewArgv(argv, params, { path: "Documents", limit: " 5 " }).slice(0, 2), ["find", "./Documents"]);
  assert.equal(previewArgv(argv, params, { limit: "5" })[5], "WHERE size > 10M ORDER BY size DESC LIMIT 5");
  // {name:sql} is an SQL string literal; {{ }} are literal braces
  assert.deepEqual(previewArgv(["ps", "WHERE comm LIKE '%' || {name:sql}", "{{x}}"], [{ name: "name", type: "text" }], { name: "it's" }), [
    "ps",
    "WHERE comm LIKE '%' || 'it''s'",
    "{x}",
  ]);
  // an optional value left empty drops its argument
  assert.deepEqual(previewArgv(["ls", "{path}"], [{ name: "path", type: "path" }], { path: "" }), ["ls"]);
});

test("showing words", () => {
  assert.equal(quoteWord("/home/a"), "/home/a");
  assert.equal(quoteWord("a b"), '"a b"');
  assert.equal(quoteWord("it's"), `"it's"`);
  assert.equal(quoteWord("WHERE kind = 'dir' AND depth <= 3"), `"WHERE kind = 'dir' AND depth <= 3"`);
  // with a character that is special in double quotes: single quotes, escaped
  assert.equal(quoteWord("it's $HOME"), `'it'\\''s $HOME'`);
  assert.equal(quoteWord("don't!"), `'don'\\''t!'`);
  assert.equal(quoteWord('say "hi"'), `'say "hi"'`);
  assert.equal(showCommand(["du", "~", "--sql", "WHERE x > 1"]), 'du ~ --sql "WHERE x > 1"');
  assert.equal(showCommand(["find", "C:\\My Files\\x", "WHERE a != 'b'", "a $b", "C:\\a b\\", "x !y"]), `find "C:\\My Files\\x" "WHERE a != 'b'" 'a $b' 'C:\\a b\\' 'x !y'`);
  for (const w of ["it's", "a\\b c", "a b\\", 'x "y" z']) assert.deepEqual(splitCommand(showCommand([w])).argv, [w]);
});

test("free command words", () => {
  assert.deepEqual(splitCommand("df -h").argv, ["df", "-h"]);
  assert.deepEqual(splitCommand('  ls   "My Documents"  ').argv, ["ls", "My Documents"]);
  assert.deepEqual(splitCommand(`ps -e --sql "WHERE comm = 'ssh'"`).argv, ["ps", "-e", "--sql", "WHERE comm = 'ssh'"]);
  assert.deepEqual(splitCommand('echo ""').argv, ["echo", ""]);
  assert.deepEqual(splitCommand("gvnix df").argv, ["df"]);
  assert.ok(splitCommand('ls "open').error);
  assert.deepEqual(splitCommand("").argv, []);
});

test("CSV", () => {
  assert.equal(toCsv(["a", "b"], [{ a: 1, b: 'x,"y"' }, { a: null }], (v) => (v == null ? "" : String(v))), 'a,b\r\n1,"x,""y"""\r\n,\r\n');
});

test("stderr summary", () => {
  const s = summarizeStderr("find: '/a': Permission denied\nfind: '/b': Permission denied\nother\n");
  assert.equal(s.lines.length, 3);
  assert.equal(s.denied, 2);
});

test("NDJSON split across chunks", () => {
  const sp = lineSplitter();
  assert.deepEqual(sp.push('{"type":"start"}\n{"type":"ro'), ['{"type":"start"}']);
  assert.deepEqual(sp.push('ws","rows":[]}\n\n{"a":'), ['{"type":"rows","rows":[]}']);
  assert.deepEqual(sp.push("1}"), []);
  assert.deepEqual(sp.end(), ['{"a":1}']);
  assert.deepEqual(sp.end(), []);
});

test("columns keep the first row's order, later keys appended", () => {
  const c = addColumns([], [{ b: 1, a: 2 }]);
  assert.deepEqual(c, ["b", "a"]);
  assert.deepEqual(addColumns(c, [{ a: 1, c: 3 }, { d: 1 }]), ["b", "a", "c", "d"]);
  assert.equal(addColumns(c, [{ a: 1 }]), c);
});

const EX = `Examples of ps (\`ps --examples=WORD\` shows the ones that match WORD):

As procps \`ps\`
  gvnix ps                                         # yours, on this terminal
  gvnix ps -eo pid,user=OWNER,rss,comm             # your columns # with a hash
  gvnix ps -e --sql "WHERE comm = 'ssh'"

1a. Threads
  gvnix ps -L -p 1                            # one row per thread, with LWP
  a note line
`;

test("examples text", () => {
  const l = parseExamples(EX);
  assert.equal(l[0].kind, "heading");
  assert.equal(l[2].kind, "heading");
  assert.equal(l[2].text, "As procps `ps`");
  assert.deepEqual(l[3], { kind: "example", text: l[3].text, command: "ps", comment: "yours, on this terminal" });
  assert.equal((l[4] as { command: string }).command, "ps -eo pid,user=OWNER,rss,comm");
  assert.equal((l[4] as { comment: string }).comment, "your columns # with a hash");
  assert.equal((l[5] as { command: string }).command, `ps -e --sql "WHERE comm = 'ssh'"`);
  assert.equal((l[5] as { comment: string }).comment, "");
  assert.equal(l[l.length - 1].kind, "text");
  assert.equal(l[l.length - 1].text, "  a note line");
  const f = filterExamples(l, "thread");
  assert.deepEqual(f.map((x) => x.kind), ["heading", "example"]);
  assert.equal(f[0].text, "1a. Threads");
  assert.equal(filterExamples(l, " ").length, l.length);
});

test("run summary for the status bar", () => {
  const base = { running: false, rows: [], output: "rows" as const };
  assert.equal(runSummary(undefined), "");
  assert.equal(runSummary({ ...base, running: true, rows: new Array(1234) }), "Running… 1,234 rows");
  assert.equal(runSummary({ ...base, end: { code: 0, rows: 52, ms: 70 } }), "52 rows in 0.07 s");
  assert.equal(runSummary({ ...base, output: "text", end: { code: 0, rows: 1, ms: 5 } }), "1 line in 0.01 s");
  assert.equal(runSummary({ ...base, end: { code: 1, rows: 0, ms: 5, stopped: null } }), "Exit 1");
  assert.equal(runSummary({ ...base, end: { code: null, rows: 10000, ms: 5, stopped: "limit" } }), "Stopped at the limit");
  assert.equal(runSummary({ ...base, end: { code: null, rows: 3, ms: 5, stopped: "timeout" } }), "Stopped after the time limit");
  assert.equal(runSummary({ ...base, cancelled: true }), "Cancelled");
  assert.equal(runSummary({ ...base, error: "bad" }), "Not run");
});

test("own copies of snippets", () => {
  const info = {
    key: "system:disk.biggest-folders",
    group: "system" as const,
    own: false,
    file: null,
    argv: ["du", "{path}"],
    fields: null,
    snippet: {
      version: 1, id: "disk.biggest-folders", title: "Biggest folders", category: "disk", command: "du {path}", output: "rows" as const,
      params: [
        { name: "path", label: "Folder", type: "path" as const, default: "~" },
        { name: "limit", label: "How many", type: "int" as const, default: 30 },
      ],
    },
  };
  assert.deepEqual(formValues(info, { limit: "5" }), { path: "~", limit: "5" });
  const c = ownCopy(info, { limit: "5" }, "du -a {path}", "Biggest folders");
  assert.equal(c.id, "my.disk.biggest-folders");
  assert.equal(c.command, "du -a {path}");
  assert.equal(c.params![1].default, 5);
  assert.equal(c.params![0].default, "~");
  const n = ownCopy(info, {}, undefined, suggestedName("Biggest folders"));
  assert.equal(n.title, "My biggest folders");
  assert.equal(n.id, "my.biggest-folders");
  assert.equal(n.command, "du {path}");
  // the user's own keeps its id when saved under the same name
  assert.equal(ownCopy({ ...info, group: "user", own: true }, {}, "x", "Biggest folders").id, "disk.biggest-folders");
  // one from a team's file becomes an own copy, as a built-in one does
  assert.equal(ownCopy({ ...info, group: "user" }, {}, "x", "Biggest folders").id, "my.disk.biggest-folders");
  assert.equal(slug("Ünïcode & spaces!"), "unicode-spaces");
  assert.equal(slug("!!!"), "snippet");
});

test("the light on a tab", () => {
  const end = { code: 0, stderr: "" };
  assert.equal(lightOf(undefined), null);
  assert.equal(lightOf({ running: true, waiting: 0 }), "waiting");
  assert.equal(lightOf({ running: true }), "running");
  assert.equal(lightOf({ running: false, end }), "done");
  assert.equal(lightOf({ running: false, end: { code: null, stderr: "", stopped: "limit", truncated: true } }), "done");
  assert.equal(lightOf({ running: false, end: { code: 1, stderr: "" } }), "done");
  assert.equal(lightOf({ running: false, end: { code: 1, stderr: "gvnix: find: /x: Permission denied\n" } }), "done");
  assert.equal(lightOf({ running: false, end: { code: 1, stderr: "gvnix: find: /x: No such file or directory\n" } }), "error");
  assert.equal(lightOf({ running: false, end: { code: null, stderr: "", stopped: "timeout", timed_out: true } }), "error");
  assert.equal(lightOf({ running: false, end: { code: null, stderr: "" } }), "error");
  assert.equal(lightOf({ running: false, error: "refused" }), "error");
  assert.equal(lightOf({ running: false, cancelled: true }), null);
  assert.equal(lightOf({ running: false, end: { code: null, stderr: "", stopped: "cancelled" } }), null);
});
