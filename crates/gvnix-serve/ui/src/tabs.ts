// The side tabs (L1): one per opened item, most recent first, at most 8. Tabs and their
// values are kept in this browser (localStorage); results only in memory.

import type { Deleted, Folders } from "./deleting";
import type { EndEvent, FieldsInfo, Row } from "./ndjson";

export const MAX_TABS = 8;
const KEY = "gvnix.playground.tabs";

export interface Tab {
  id: string;
  kind: "snippet" | "free" | "snapshots" | "indexes" | "activity";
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

export function loadTabs(): Saved {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (v && Array.isArray(v.tabs)) {
      const tabs = (v.tabs as Tab[]).filter((t) => t && typeof t.id === "string" && (t.kind !== "snippet" || t.key)).slice(0, MAX_TABS);
      const active = tabs.some((t) => t.id === v.active) ? v.active : (tabs[0]?.id ?? null);
      return { tabs, active };
    }
  } catch {
    /* start fresh */
  }
  return { tabs: [], active: null };
}

export function saveTabs(s: Saved) {
  try {
    localStorage.setItem(KEY, JSON.stringify(s));
  } catch {
    /* storage full or off: tabs only last this visit */
  }
}

export const newId = () => Math.random().toString(36).slice(2, 10);

/** A run's state, in memory only. */
export interface RunState {
  running: boolean;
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
  /** the snapshot this run saves */
  saving?: string;
  /** the file index this run makes */
  indexing?: string;
}
