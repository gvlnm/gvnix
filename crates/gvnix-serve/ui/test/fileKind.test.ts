import assert from "node:assert/strict";
import { test } from "node:test";
import { endingOf, FILE_KINDS, fileKindOf, iconColumn } from "../src/fileKind.ts";
import type { Field, Kind } from "../src/format.ts";
import { markOf } from "../src/deleting.ts";
import { FORMATS, TEXT } from "../src/exports.ts";
import { addColumns, noteKinds } from "../src/ndjson.ts";
import en from "../src/lang/en.json" with { type: "json" };

const path: Field = { name: "path", type: "Path" };
const kind = (row: Record<string, unknown>, argv = ["ls"]) => fileKindOf(row, "path", path, argv);

test("the ending of a name", () => {
  assert.equal(endingOf("/a/b/Photo.JPG"), "picture");
  assert.equal(endingOf("C:\\x.d\\setup.exe"), "program");
  assert.equal(endingOf("backup.tar.gz"), "archive");
  assert.equal(endingOf("/lib/libc.so.6"), "program");
  assert.equal(endingOf("/a.zip/readme"), undefined);
  assert.equal(endingOf(".png"), undefined);
  assert.equal(endingOf("a."), undefined);
  assert.equal(endingOf("a.constructor"), undefined);
});

test("the kind comes before the ending", () => {
  assert.equal(kind({ path: "photos.zip", kind: "dir" }), "folder");
  assert.equal(kind({ path: "a.png", kind: "symlink" }), "link");
  assert.equal(kind({ path: "sda", kind: "block" }), "device");
  assert.equal(kind({ path: "s", kind: "socket" }), "channel");
  assert.equal(kind({ path: "a.png", kind: "file" }), "picture");
  assert.equal(kind({ path: "a.sh", kind: "file", mode: 0o755 }), "code");
  assert.equal(kind({ path: "run", kind: "file", mode: 0o755 }), "program");
  assert.equal(kind({ path: "README", kind: "file", mode: 0o644 }), "file");
});

test("without a kind it does not pretend to know", () => {
  assert.equal(kind({ path: "/a/b" }, ["locate", "b"]), "unknown");
  assert.equal(kind({ path: "/a/b.mp4" }, ["locate", "b"]), "video");
  assert.equal(kind({ path: "/a/b/" }), "folder");
  assert.equal(kind({ path: "/a/b" }, ["find", "/a", "-type", "d"]), "folder");
  assert.equal(kind({ path: "/a/b" }, ["find", "/a", "-type", "f"]), "file");
  assert.equal(kind({ path: "/a/b" }, ["find", "/a", "!", "-type", "f"]), "unknown");
  assert.equal(kind({ path: "/a/b" }, ["find", "/a", "-type", "f", "-o", "-type", "d"]), "unknown");
  assert.equal(kind({ path: null }), null);
  assert.equal(kind({ path: "" }), null);
  // grep's `kind` is another one
  assert.equal(fileKindOf({ file: "notes", kind: "match" }, "file", { name: "file", type: "Path" }, ["grep"]), "file");
});

test("one column, and only one that holds paths", () => {
  const f = (...names: [string, string, string?][]) => new Map(names.map(([name, type, doc]) => [name, { name, type, doc }]));
  const k = (m: Map<string, Field>) => new Map<string, Kind>([...m].map(([n, x]) => [n, x.type === "Path" ? "path" : "text"]));
  const ls = f(["dir", "Path", "directory being listed"], ["name", "Path"], ["path", "Path"], ["target", "Path"], ["owner", "Str"]);
  assert.equal(iconColumn(["dir", "owner", "name", "path"], k(ls), ls), "name");
  assert.equal(iconColumn(["owner", "dir"], k(ls), ls), "dir");
  assert.equal(iconColumn(["owner", "n"], k(ls), ls), undefined);
  // ps has a text called `name`
  const ps = f(["name", "Str"]);
  assert.equal(iconColumn(["name"], k(ps), ps), undefined);
  const df = f(["target", "Path", "mount point"]);
  assert.equal(iconColumn(["source", "target"], k(df), df), "target");
  assert.equal(fileKindOf({ target: "/boot" }, "target", df.get("target"), ["df"]), "folder");
  assert.equal(fileKindOf({ target: "x" }, "target", ls.get("target"), ["ls"]), "unknown");
});

test("every icon has a word", () => {
  const words = Object.keys(en).filter((k) => k.startsWith("icon."));
  assert.deepEqual(words.sort(), FILE_KINDS.map((k) => `icon.${k}`).sort());
});

test("a kind told beside the rows is for the icon only", () => {
  const rows = [{ path: "t/photos.zip" }, { path: "t/photos.zip" }, { path: "t/x" }];
  noteKinds(rows, ["dir", null, "file"]);
  const argv = ["find", "t"];
  assert.deepEqual(rows.map((r) => kind(r, argv)), ["folder", "archive", "file"]);
  const columns = addColumns([], rows);
  assert.deepEqual(columns, ["path"]);
  const cell = (v: unknown) => String(v);
  for (const f of [TEXT, ...FORMATS]) assert.doesNotMatch(f.make(columns, rows, cell, "t"), /\bkind\b|\bdir\b/, f.id);
  // nor does it make files of them that the page offers to delete
  assert.equal(markOf(rows[2], argv, { anyCase: false, list: [] }), null);
});
