import assert from "node:assert/strict";
import { test } from "node:test";
import { fileName, newestSame, snapshotName, type Snapshot } from "../src/snapshotNames.ts";
import { formatValue, previewArgv } from "../src/format.ts";

test("names", () => {
  assert.equal(snapshotName(new Date(2026, 0, 2, 3, 4)), "2026-01-02-0304");
  assert.equal(fileName(" before the  update "), "before-the-update");
  for (const bad of ["", " ", ".x", "a/b", "s:x", "é", "x".repeat(129)]) assert.equal(fileName(bad), null, bad);
});

test("the newest of the same command is offered", () => {
  const s = (name: string, same: boolean) => ({ name, same }) as Snapshot;
  assert.equal(newestSame([s("u:c", false), s("u:b", true), s("u:a", true)]), "u:b");
  assert.equal(newestSame([s("u:c", false)]), "");
});

test("a snapshot's name goes inside its option", () => {
  assert.deepEqual(previewArgv(["du", "--diff={since}"], [{ name: "since", type: "snapshot" }], { since: "u:a" }), ["du", "--diff=u:a"]);
});

test("a list that comes as text reads like one", () => {
  assert.equal(formatValue("[sleep, 60]", "list"), "sleep 60");
});
