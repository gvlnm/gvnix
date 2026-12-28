// The questions of a category for its page, in the order the user chose.

import type { Tree, TreeItem } from "./api";

export type Sort = "priority" | "title" | "runs";
export const sortOf = (s: string | undefined): Sort => (s === "title" || s === "runs" ? s : "priority");

export function questionsOf(tree: Tree | undefined, id: string, sort: Sort): TreeItem[] {
  // "Frequently used" repeats what the other groups have
  const all = (tree?.groups ?? []).filter((g) => g.id !== "frequent").flatMap((g) => g.categories.filter((c) => c.id === id).flatMap((c) => c.items));
  const title = (a: TreeItem, b: TreeItem) => a.title.localeCompare(b.title);
  const priority = (a: TreeItem, b: TreeItem) => b.priority - a.priority;
  const runs = (a: TreeItem, b: TreeItem) => b.runs - a.runs;
  const by = { title: [title], priority: [priority, runs, title], runs: [runs, priority, title] }[sort];
  return all.sort((a, b) => by.reduce((n, f) => n || f(a, b), 0));
}
