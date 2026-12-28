// Which rows of a result may be selected for deletion (pure; tested). The server has the last
// word: it looks at each file again (crates/gvnix-serve/src/remove.rs).

import type { Row } from "./ndjson";

export type Mark = "file" | "locked" | null;

/** Whether a row is a file that may be selected, one in a protected folder, or neither. */
export function markOf(row: Row, argv: string[], folders: Folders): Mark {
  const path = row.path;
  if (typeof path !== "string" || row.change === "removed") return null;
  const all = argv[0] === "locate" || (argv[0] === "find" && argv.some((a, i) => a === "-type" && argv[i + 1] === "f"));
  if (!("kind" in row ? row.kind === "file" : all)) return null;
  return isUnder(path, folders) ? "locked" : "file";
}

export interface Folders {
  /** Capital and small letters are the same (Windows, macOS): the list has small ones. */
  anyCase: boolean;
  list: string[];
}

export function isUnder(path: string, folders: Folders): boolean {
  const p = (folders.anyCase ? path.toLowerCase() : path).replace(/\\/g, "/");
  return folders.list.some((f) => p.startsWith(f.replace(/\\/g, "/") + "/"));
}

export interface Checked {
  path: string;
  /** why it stays; the rest is missing then */
  refused?: string;
  real?: string;
  size?: number;
  warnings?: string[];
  no_trash?: string | null;
}
export interface Check {
  ticket: string;
  trash: string;
  files: Checked[];
}
export interface Deleted {
  path: string;
  size: number;
  error: string | null;
}

/** The files that go when the person says so, and those that stay. */
export function split(c: Check, forGood: boolean) {
  const go = c.files.filter((f) => !f.refused && (forGood || !f.no_trash));
  const stay = c.files.filter((f) => !go.includes(f)).map((f) => ({ path: f.path, why: f.refused ?? f.no_trash! }));
  return { go, stay, bytes: go.reduce((n, f) => n + (f.size ?? 0), 0) };
}
