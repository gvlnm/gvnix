import { test } from "node:test";
import assert from "node:assert/strict";
import { indexName } from "../src/indexNames.ts";
import { firstMessages } from "../src/format.ts";

test("an index is named after its folder", () => {
  const of = (f: string) => indexName(f, "/home/u");
  assert.deepEqual(["~", "/home/u/", "/", "~/sites/blog", "/home/u/docs", "/var/log", " ", "~/été 1"].map(of), ["home", "home", "whole-computer", "sites-blog", "docs", "var-log", "", "ete-1"]);
  const win = (f: string) => indexName(f, "C:\\Users\\u");
  assert.deepEqual(["C:\\", "D:", "C:\\Users\\u\\Documents", "C:\\Users\\u"].map(win), ["drive-c", "drive-d", "Documents", "home"]);
});

test("messages that matter come first", () => {
  const m = firstMessages("find: a: Permission denied\nfind: b: Permission denied\nfind: c: No such file\n", 2);
  assert.deepEqual(m.lines, ["find: c: No such file", "find: a: Permission denied", "find: b: Permission denied"]);
  assert.equal(m.first.length, 1);
  assert.equal(firstMessages("x: Permission denied\n", 2).first.length, 0);
});
