// Splitting a streamed NDJSON body into JSON values as chunks arrive (pure; tested).

import type { Folders } from "./deleting";

export interface LineSplitter {
  /** Feed decoded text; returns the complete lines it finished. */
  push(text: string): string[];
  /** The last line, when the body did not end with a newline. */
  end(): string[];
}

export function lineSplitter(): LineSplitter {
  let rest = "";
  return {
    push(text) {
      rest += text;
      const parts = rest.split("\n");
      rest = parts.pop() ?? "";
      return parts.filter((l) => l.trim() !== "");
    },
    end() {
      const l = rest;
      rest = "";
      return l.trim() === "" ? [] : [l];
    },
  };
}

export type Row = Record<string, unknown>;

/** What each row's file is, when the command typed does not say it: only for its icon. It is beside the
 *  rows, so that the table, a copy, a download and a search have what the command gives. */
const kinds = new WeakMap<Row, string>();
export function noteKinds(rows: Row[], of: (string | null)[] | undefined) {
  of?.forEach((k, i) => k !== null && rows[i] && kinds.set(rows[i], k));
}
export const notedKind = (row: Row) => kinds.get(row);

export interface EndEvent {
  type: "end";
  code: number | null;
  rows: number;
  truncated: boolean;
  timed_out: boolean;
  ms: number;
  stderr: string;
  /** why it stopped early: the row limit, the time limit, or not early */
  stopped?: "limit" | "timeout" | null;
  /** the server kept only the first 64 KiB of messages */
  stderr_truncated?: boolean;
}

/** What `gvnix describe` says about an applet's fields (null for some commands). */
export interface FieldsInfo {
  schema?: { fields: { name: string; type: string; doc?: string }[] };
}

export type RunEvent =
  | { type: "queued"; ticket: string; before: number }
  | { type: "start"; id?: string; argv: string[]; output: "rows" | "text"; fields?: FieldsInfo | null; protected?: Folders | null }
  | { type: "rows"; rows: Row[]; kinds?: (string | null)[] }
  | { type: "lines"; lines: string[] }
  | EndEvent;

/** Column order: the first row's keys, then any key a later row adds. */
export function addColumns(columns: string[], rows: Row[]): string[] {
  let out = columns;
  const seen = new Set(columns);
  for (const r of rows) {
    for (const k of Object.keys(r)) {
      if (!seen.has(k)) {
        if (out === columns) out = columns.slice();
        out.push(k);
        seen.add(k);
      }
    }
  }
  return out;
}
