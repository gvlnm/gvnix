import assert from "node:assert/strict";
import { test } from "node:test";
import { isUnder, markOf, split } from "../src/deleting.ts";

const unix = { anyCase: false, list: ["/usr", "/etc"] };
const win = { anyCase: true, list: ["c:\\windows"] };

test("only files can be selected", () => {
  const find = ["find", "/x", "-type", "f"];
  assert.equal(markOf({ path: "/x/a" }, find, unix), "file");
  assert.equal(markOf({ path: "/x/a" }, ["find", "/x"], unix), null);
  assert.equal(markOf({ path: "/x/a", kind: "dir" }, find, unix), null);
  assert.equal(markOf({ path: "/x/a", kind: "file" }, ["du", "-a"], unix), "file");
  assert.equal(markOf({ path: "/x/a" }, ["du"], unix), null);
  assert.equal(markOf({ path: "/x/a", change: "removed" }, find, unix), null);
  assert.equal(markOf({ path: null }, find, unix), null);
  assert.equal(markOf({ path: "/usr/bin/a" }, find, unix), "locked");
});

test("protected folders", () => {
  assert.equal(isUnder("/usr/a", unix), true);
  assert.equal(isUnder("/usrs/a", unix), false);
  assert.equal(isUnder("/USR/a", unix), false);
  assert.equal(isUnder("C:\\Windows\\a.dll", win), true);
  assert.equal(isUnder("C:/WINDOWS/a.dll", win), true);
  assert.equal(isUnder("C:\\Windows.old\\a", win), false);
});

test("what goes and what stays", () => {
  const c = { ticket: "t", trash: "Trash", files: [
    { path: "a", real: "/a", size: 5, no_trash: null },
    { path: "b", real: "/b", size: 7, no_trash: "too large" },
    { path: "c", refused: "protected" },
  ] };
  assert.deepEqual(split(c, false).go.map((f) => f.path), ["a"]);
  assert.deepEqual(split(c, false).stay, [{ path: "b", why: "too large" }, { path: "c", why: "protected" }]);
  assert.equal(split(c, true).bytes, 12);
});
