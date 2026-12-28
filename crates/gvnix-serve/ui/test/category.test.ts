import { test } from "node:test";
import assert from "node:assert/strict";
import { questionsOf, sortOf } from "../src/categoryList.ts";
import type { Tree } from "../src/api.ts";

test("the questions of a category in the chosen order", () => {
  const i = (key: string, title: string, runs: number, priority: number, group: "system" | "user" = "system") => ({ key, title, applet: "du", group, runs, priority });
  const cat = (items: ReturnType<typeof i>[]) => [{ id: "disk", title: "Disk", items }, { id: "text", title: "Text", items: [i("t", "T", 9, 1)] }];
  const [a, b, c, d] = [i("a", "Alpha", 1, -1), i("b", "Beta", 0, 0), i("c", "Gamma", 5, 0), i("d", "Delta", 0, 1, "user")];
  const tree: Tree = {
    problems: [],
    groups: [
      { id: "frequent", title: "", categories: cat([c]) },
      { id: "system", title: "", categories: cat([a, b, c]) },
      { id: "user", title: "", categories: [cat([d])[0]] },
    ],
  };
  const keys = (s: "priority" | "title" | "runs") => questionsOf(tree, "disk", s).map((x) => x.key).join("");
  assert.equal(keys("priority"), "dcba");
  assert.equal(keys("title"), "abdc");
  assert.equal(keys("runs"), "cadb");
  assert.deepEqual(questionsOf(undefined, "disk", "title"), []);
  assert.equal(sortOf("x"), "priority");
});
