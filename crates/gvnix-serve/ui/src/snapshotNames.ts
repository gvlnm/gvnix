// Pure: snapshots' names and which one to offer (tested by test/snapshots.test.ts).

export interface Snapshot {
  /** u:du/before-update */
  id: string;
  /** what --diff takes: u:before-update */
  name: string;
  label: string;
  applet: string;
  /** nanoseconds since 1970 */
  created: number;
  rows: number;
  command: string;
  /** of the command asked about, with the same folder and options */
  same: boolean;
  own: boolean;
  bytes: number;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** The name offered: the moment, `2026-12-28-1432`. */
export const snapshotName = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}`;

/** What the server makes of a typed name (spaces become `-`); null: it would refuse it. */
export function fileName(typed: string): string | null {
  const n = typed.trim().split(/\s+/).join("-");
  return /^[A-Za-z0-9_-][A-Za-z0-9._-]*$/.test(n) && n.length <= 128 ? n : null;
}

/** The snapshot to compare with when none is chosen: the newest of the same command. The list
 *  comes newest first. */
export const newestSame = (l: Snapshot[]): string => l.find((s) => s.same)?.name ?? "";
