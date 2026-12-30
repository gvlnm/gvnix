// The side tabs (L1): one per opened item, most recent first, at most 8. Tabs and their
// values are kept by the server (in this browser when several people share it with a
// password); results only in memory.

import { api, get } from "./api";
import type { Deleted, Folders } from "./deleting";
import type { EndEvent, FieldsInfo, Row } from "./ndjson";

export const MAX_TABS = 8;
const KEY = "gvnix.playground.tabs";

export interface Tab {
  id: string;
  kind: "snippet" | "free" | "snapshots" | "indexes" | "activity" | "settings" | "category" | "terminal";
  /** snippet key, like system:files.biggest */
  key?: string;
  /** the tree group it was opened from (to show the selection there) */
  from?: string;
  category: string;
  title: string;
  /** the values typed into the form (missing: the default) */
  values: Record<string, string>;
  /** the command template as the user changed it (missing: the snippet's own) */
  edited?: string;
  /** free command: the line and how to show it */
  line?: string;
  output?: "rows" | "text";
}

export interface Saved {
  tabs: Tab[];
  active: string | null;
}

/** What was kept, as far as it can be used; null: nothing was. */
export function readTabs(v: unknown): Saved | null {
  const s = v as Saved | null;
  if (!s || !Array.isArray(s.tabs)) return null;
  const tabs = s.tabs.filter((t) => t && typeof t.id === "string" && (t.kind !== "snippet" || t.key)).slice(0, MAX_TABS);
  const active = tabs.some((t) => t.id === s.active) ? s.active : (tabs[0]?.id ?? null);
  return { tabs, active };
}

/** The server's, else those that an earlier version kept in this browser. */
export async function loadTabs(server: boolean): Promise<Saved> {
  let s: Saved | null = null;
  if (server) s = readTabs(await get("/api/tabs").catch(() => null));
  try {
    s ??= readTabs(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    /* start fresh */
  }
  return s ?? { tabs: [], active: null };
}

let waiting: { text: string; timer: number } | null = null;

export function saveTabs(s: Saved, server: boolean) {
  const text = JSON.stringify(s);
  try {
    if (server) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, text);
  } catch {
    /* storage full or off: tabs only last this visit */
  }
  if (!server) return;
  if (waiting) clearTimeout(waiting.timer);
  waiting = { text, timer: window.setTimeout(sendTabs, 400) };
}

/** Sends what waits, now: after a pause in typing, and when the page closes. */
export function sendTabs() {
  if (!waiting) return;
  clearTimeout(waiting.timer);
  const { text } = waiting;
  waiting = null;
  api("PUT", "/api/tabs", JSON.parse(text), true).catch(() => undefined);
}

export const newId = () => Math.random().toString(36).slice(2, 10);

/** A run's state, in memory only. */
export interface RunState {
  running: boolean;
  /** no place is free yet: so many are before it */
  waiting?: number;
  started: number;
  argv: string[];
  output: "rows" | "text";
  columns: string[];
  rows: Row[];
  /** the fields from the start event (null: none known) */
  fields?: FieldsInfo | null;
  end?: EndEvent;
  /** refused before running (a bad value), or the server went away */
  error?: string;
  cancelled?: boolean;
  /** the server's name for this run, and the folders in which nothing is deleted (null: files
   *  of this result cannot be deleted from here) */
  id?: string;
  protected?: Folders | null;
  /** what became of files deleted from the result, by path */
  deleted?: Record<string, Deleted & { forGood: boolean }>;
  /** the changed command it is from ("": the snippet as it is) */
  from?: string;
  /** the snapshot this run saves */
  saving?: string;
  /** the file index this run makes */
  indexing?: string;
}
