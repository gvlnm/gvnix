// Pure helpers (no React, no DOM): value formatting, the command preview, the free command's
// word splitting, CSV. Tested by test/format.test.ts with `node --test`.

export interface Field {
  name: string;
  type: string; // U64 I64 F64 Str Path Time Dur Mode List Bool ...
  doc?: string;
}

/** How one column shows its values. */
export type Kind = "bytes" | "time" | "dur" | "mode" | "pct" | "float" | "int" | "path" | "list" | "text";

const PCT = new Set(["pcpu", "pmem", "use_pct", "iuse_pct"]);

/** The display kind of a column, from its schema field (or only its name, without one). */
export function kindOf(name: string, f?: Field): Kind {
  if (PCT.has(name)) return "pct";
  if (!f) return "text";
  switch (f.type) {
    case "Time":
      return "time";
    case "Dur":
      return "dur";
    case "Mode":
      return "mode";
    case "Path":
      return "path";
    case "List":
      return "list";
    case "F64":
      return "float";
    case "U64":
    case "I64":
      return /\bbytes?\b/i.test(f.doc ?? "") ? "bytes" : "int";
    default:
      return "text";
  }
}

/** The kinds of columns that a query makes itself: `sum(rss) AS memory` is shown as rss is, a count as a number. */
export function madeKinds(argv: string[], fields: Map<string, Field>): Map<string, Kind> {
  const made = new Map<string, Kind>();
  const i = argv.findIndex((a) => a === "--sql" || a.startsWith("--sql="));
  if (i < 0) return made;
  // without the texts in quotes, which may look like SQL
  const sql = (argv[i] === "--sql" ? (argv[i + 1] ?? "") : argv[i].slice(6)).replace(/'(?:[^']|'')*'/g, "''");
  const set = (name: string, k: Kind) => made.set(name, made.has(name) && made.get(name) !== k ? "text" : k);
  for (const m of sql.matchAll(/\b(sum|total|min|max|avg)\(\s*(\w+)\s*\)\s+AS\s+(\w+)/gi)) {
    if (fields.has(m[2])) set(m[3], kindOf(m[2], fields.get(m[2])));
  }
  for (const m of sql.matchAll(/\bcount\([^()]*\)\s+AS\s+(\w+)/gi)) set(m[1], "int");
  return made;
}

export const isNumericKind = (k: Kind) =>
  k === "bytes" || k === "dur" || k === "pct" || k === "float" || k === "int" || k === "time";

/** 1536 -> "1.5 KiB"; below 1 KiB in bytes. Negative sizes keep their sign. */
export function humanBytes(n: number): string {
  const neg = n < 0;
  let v = Math.abs(n);
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const s = i === 0 ? `${v} B` : `${v.toFixed(1)} ${units[i]}`;
  return neg ? `-${s}` : s;
}

/** Nanoseconds -> "1h 2m 3s" ("2d 3h 4m" past a day; "250 ms" below a second). */
export function humanDuration(ns: number): string {
  if (!Number.isFinite(ns)) return "";
  if (ns < 0) return `-${humanDuration(-ns)}`;
  const ms = ns / 1e6;
  if (ms < 1000) return ms < 1 && ms > 0 ? "< 1 ms" : `${Math.round(ms)} ms`;
  let s = Math.floor(ms / 1000);
  const d = Math.floor(s / 86400);
  s -= d * 86400;
  const h = Math.floor(s / 3600);
  s -= h * 3600;
  const m = Math.floor(s / 60);
  s -= m * 60;
  if (d) return `${d}d ${h}h ${m}m`;
  if (h) return `${h}h ${m}m ${s}s`;
  if (m) return `${m}m ${s}s`;
  return `${s}s`;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** Nanoseconds since 1970 -> local "2025-03-01 14:05". */
export function humanTime(ns: number): string {
  if (!Number.isFinite(ns)) return "";
  const d = new Date(ns / 1e6);
  if (Number.isNaN(d.getTime())) return "";
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** One cell as text. */
export function formatValue(v: unknown, k: Kind): string {
  if (v === null || v === undefined) return "";
  if (Array.isArray(v)) return v.map((x) => (typeof x === "string" ? x : JSON.stringify(x))).join(" ");
  if (typeof v === "number") {
    switch (k) {
      case "bytes":
        return humanBytes(v);
      case "time":
        return humanTime(v);
      case "dur":
        return humanDuration(v);
      case "mode":
        return "0" + (v & 0o7777).toString(8).padStart(3, "0");
      case "pct":
        return Number.isInteger(v) ? `${v} %` : `${v.toFixed(1)} %`;
      case "float":
        return Number.isInteger(v) ? String(v) : v.toFixed(2);
      default:
        return String(v);
    }
  }
  if (typeof v === "object") return JSON.stringify(v);
  // from a snapshot, a list is its text: [sleep, 60]
  if (k === "list") return String(v).replace(/^\[(.*)\]$/s, "$1").replace(/, /g, " ");
  return String(v);
}

/** Sorting by the raw value: numbers as numbers, empty last, text naturally. */
export function compareValues(a: unknown, b: unknown): number {
  const ea = a === null || a === undefined || a === "";
  const eb = b === null || b === undefined || b === "";
  if (ea || eb) return ea && eb ? 0 : ea ? 1 : -1;
  if (typeof a === "number" && typeof b === "number") return a - b;
  const sa = Array.isArray(a) ? a.join(" ") : String(a);
  const sb = Array.isArray(b) ? b.join(" ") : String(b);
  return sa.localeCompare(sb, undefined, { numeric: true, sensitivity: "base" });
}

/** A word as a shell would need it to read back the same (for showing only). */
export function quoteWord(w: string): string {
  if (w === "") return "''";
  if (/^[A-Za-z0-9_@%+=:,./~^-]+$/.test(w)) return w;
  // double quotes, so that a person can add an SQL text as it is ("WHERE name LIKE '%x%'"), and
  // for Windows' terminal; not when sh would read something in it (the server has the same rule)
  if (!/["$`\n]|\\(?:$|[\\"$`\n])|!(?![= (])/.test(w)) return `"${w}"`;
  return `'${w.replace(/'/g, `'\\''`)}'`;
}

export interface PreviewParam {
  name: string;
  type: string;
  default?: unknown;
}

/** The command a snippet will run with these values, for showing only (the server fills the
 *  real one). Mirrors the server's rules: an empty optional value drops its argument, a path
 *  that does not start with /, ~ or . gets ./, `{name:sql}` is an SQL string literal. */
export function previewArgv(argv: string[], params: PreviewParam[], values: Record<string, string>): string[] {
  const filled: Record<string, string> = {};
  for (const p of params) {
    let v = values[p.name];
    if (v === undefined || v.trim() === "") v = p.default === undefined || p.default === null ? "" : String(p.default);
    v = v.trim();
    // the server takes the newest
    if (v === "" && p.type === "index") v = "NEWEST-INDEX";
    if (v === "") continue;
    if (p.type === "path" && !/^[/~.]/.test(v)) v = "./" + v;
    filled[p.name] = v;
  }
  const out: string[] = [];
  outer: for (const a of argv) {
    let s = "";
    let i = 0;
    while (i < a.length) {
      if (a.startsWith("{{", i)) {
        s += "{";
        i += 2;
      } else if (a.startsWith("}}", i)) {
        s += "}";
        i += 2;
      } else if (a[i] === "{") {
        const j = a.indexOf("}", i);
        if (j < 0) {
          s += a.slice(i);
          break;
        }
        const [name, mod] = a.slice(i + 1, j).split(":");
        const v = filled[name];
        if (v === undefined) continue outer;
        s += mod === "sql" ? `'${v.replace(/'/g, "''")}'` : v;
        i = j + 1;
      } else {
        s += a[i];
        i++;
      }
    }
    out.push(s);
  }
  return out;
}

export const showCommand = (argv: string[]) => argv.map(quoteWord).join(" ");

/** The free command box: words split on spaces; "double" and 'single' quotes keep spaces;
 *  a backslash escapes the next character inside double quotes and outside quotes. */
export function splitCommand(line: string): { argv: string[]; error?: string } {
  const argv: string[] = [];
  let cur = "";
  let has = false;
  let q: '"' | "'" | null = null;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (q) {
      if (c === q) q = null;
      else if (c === "\\" && q === '"' && i + 1 < line.length && /["\\]/.test(line[i + 1])) cur += line[++i];
      else cur += c;
    } else if (c === '"' || c === "'") {
      q = c;
      has = true;
    } else if (c === "\\" && i + 1 < line.length) {
      cur += line[++i];
      has = true;
    } else if (/\s/.test(c)) {
      if (has) argv.push(cur);
      cur = "";
      has = false;
    } else {
      cur += c;
      has = true;
    }
  }
  if (q) return { argv: [], error: `a ${q === '"' ? "double" : "single"} quote is not closed` };
  if (has) argv.push(cur);
  if (argv[0] === "gvnix") argv.shift();
  return { argv };
}

/** CSV (RFC 4180) of rows with these columns; cells as given by `cell`. */
export function toCsv(columns: string[], rows: Record<string, unknown>[], cell: (v: unknown, col: string) => string): string {
  const esc = (s: string) => (/[",\r\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s);
  const lines = [columns.map(esc).join(",")];
  for (const r of rows) lines.push(columns.map((c) => esc(cell(r[c], c))).join(","));
  return lines.join("\r\n") + "\r\n";
}

/** "Permission denied" lines are normal in a big folder: a short summary of stderr. */
export function summarizeStderr(stderr: string): { lines: string[]; denied: number } {
  const lines = stderr.split("\n").filter((l) => l.trim() !== "");
  const denied = lines.filter((l) => /permission denied/i.test(l)).length;
  return { lines, denied };
}

/** The messages with the usual "permission denied" last, and the first `n` of the others. */
export function firstMessages(stderr: string, n: number): { lines: string[]; denied: number; first: string[] } {
  const { lines, denied } = summarizeStderr(stderr);
  const usual = (l: string) => /permission denied/i.test(l);
  const real = lines.filter((l) => !usual(l));
  return { lines: [...real, ...lines.filter(usual)], denied, first: real.slice(0, n) };
}

/** 1234 -> "1,234" (the reader's locale). */
export const count = (n: number) => n.toLocaleString();

/** Milliseconds -> "0.4 s", "12 s", "2 min 5 s". */
export function seconds(ms: number): string {
  if (ms < 1000) return `${(ms / 1000).toFixed(2)} s`;
  if (ms < 10_000) return `${(ms / 1000).toFixed(1)} s`;
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s} s`;
  return `${Math.floor(s / 60)} min ${s % 60} s`;
}

/** One line of an applet's `--examples` text. */
export type ExampleLine =
  | { kind: "heading"; text: string }
  | { kind: "example"; text: string; command: string; comment: string }
  | { kind: "text"; text: string };

/** `gvnix X --examples` text as headings, runnable examples (`gvnix …  # comment`), and other
 *  lines. `command` is the words after `gvnix`, without the comment. */
export function parseExamples(text: string): ExampleLine[] {
  const out: ExampleLine[] = [];
  for (const raw of text.replace(/\r/g, "").split("\n")) {
    const line = raw.replace(/\s+$/, "");
    const t = line.trimStart();
    if (t === "") {
      out.push({ kind: "text", text: "" });
    } else if (/^gvnix\s/.test(t)) {
      const hash = t.search(/\s{2,}#|\s#\s/);
      const cmd = (hash >= 0 ? t.slice(0, hash) : t).replace(/^gvnix\s+/, "").trim();
      const comment = hash >= 0 ? t.slice(hash).replace(/^\s*#\s?/, "") : "";
      out.push({ kind: "example", text: line, command: cmd, comment });
    } else if (line === t && !t.startsWith("#")) {
      out.push({ kind: "heading", text: t.replace(/:$/, "") });
    } else {
      out.push({ kind: "text", text: line });
    }
  }
  while (out.length && out[out.length - 1].kind === "text" && out[out.length - 1].text === "") out.pop();
  return out;
}

/** Only the examples (and their headings) matching a search; empty search keeps all. */
export function filterExamples(lines: ExampleLine[], q: string): ExampleLine[] {
  const n = q.trim().toLowerCase();
  if (!n) return lines;
  const out: ExampleLine[] = [];
  let heading: ExampleLine | null = null;
  for (const l of lines) {
    if (l.kind === "heading") heading = l;
    else if (l.text.toLowerCase().includes(n)) {
      if (heading) {
        out.push(heading);
        heading = null;
      }
      out.push(l);
    }
  }
  return out;
}

/** The state of a run in a few words (the status bar). */
/** How a run stands: the light on its tab. Null: nothing was run, or it was cancelled. */
export type Light = "waiting" | "running" | "done" | "error";

export function lightOf(r: { running: boolean; waiting?: number; error?: string; cancelled?: boolean; end?: Parameters<typeof wentWell>[0] & { stopped?: string | null } } | undefined): Light | null {
  if (!r) return null;
  if (r.running) return r.waiting === undefined ? "running" : "waiting";
  if (r.error) return "error";
  if (r.cancelled || !r.end || r.end.stopped === "cancelled") return null;
  return wentWell(r.end) ? "done" : "error";
}

/** A result that can be used: also one cut at the row limit, one without the places that only
 *  others may read, and "nothing found" (`grep` ends with 1 then, and says nothing). */
export function wentWell(e: { code: number | null; stderr: string; stopped?: string | null; truncated?: boolean; timed_out?: boolean }): boolean {
  if (e.stopped === "timeout" || e.timed_out) return false;
  if (e.code === 0 || e.stopped === "limit" || e.truncated) return true;
  const { lines, denied } = summarizeStderr(e.stderr);
  return e.code === 1 && lines.length === 0 ? true : e.code !== 126 && lines.length > 0 && denied === lines.length;
}

export function runSummary(r: {
  running: boolean;
  waiting?: number;
  rows: unknown[];
  output: "rows" | "text";
  error?: string;
  cancelled?: boolean;
  end?: { code: number | null; rows: number; ms: number; stopped?: string | null; truncated?: boolean; timed_out?: boolean };
} | undefined): string {
  if (!r) return "";
  const unit = (n: number) => (r.output === "text" ? (n === 1 ? "line" : "lines") : n === 1 ? "row" : "rows");
  if (r.running && r.waiting !== undefined) return "Waiting";
  if (r.running) return `Running… ${count(r.rows.length)} ${unit(r.rows.length)}`;
  if (r.error) return "Not run";
  if (r.cancelled) return "Cancelled";
  const e = r.end;
  if (!e) return "";
  if (e.stopped === "limit" || (e.stopped === undefined && e.truncated)) return "Stopped at the limit";
  if (e.stopped === "timeout" || (e.stopped === undefined && e.timed_out)) return "Stopped after the time limit";
  if (e.code !== 0) return `Exit ${e.code ?? "?"}`;
  return `${count(e.rows)} ${unit(e.rows)} in ${seconds(e.ms)}`;
}
