// The filter builder's logic without the page (tested). The server reads and writes the SQL
// (crates/gvnix-serve/src/filter.rs); here is only what a person sees and changes.

import { fill, list, maybe, plural, t, type Key } from "./i18n.ts";
import { kindOf, type Field as Shown } from "./format.ts";

export type Join = "all" | "any" | "none";
export const OPS = [
  "contains", "not_contains", "starts", "not_starts", "ends", "not_ends", "is", "is_not", "one_of", "not_one_of", "matches", "not_matches",
  "more", "at_least", "less", "at_most", "between", "in_last", "not_in_last", "since", "before", "yes", "no", "has_value", "has_none",
] as const;
export type Op = (typeof OPS)[number];
export type Val = { param: string } | { text: string } | { number: string } | { time: string };
export type Kind = "text" | "number" | "real" | "time" | "duration" | "yes_no" | "list";

/** `id`: the page's own, to find a part again; the server does not read it. */
export interface Group { id?: number; kind: "group"; join: Join; items: Node[]; unknown?: boolean }
export interface Cond { id?: number; kind: "cond"; field: string; op: Op; values: Val[]; any_case?: boolean; unknown?: boolean }
export interface Kept { id?: number; kind: "sql"; text: string }
export type Node = Group | Cond | Kept;
export type Sort = { by: { field: string; desc: boolean } } | { sql: string };
export interface Filter { root: Group; sort: Sort[]; limit: Val | null }
export interface Field { name: string; kind: Kind; doc: string; made: boolean }
export type ReadAnswer = { can: false; why: string } | { can: true; filter: Filter; sql: string; fields: Field[]; sorts: string[] };
export interface Wrong { at: number[]; code: string; why: string }
export type WriteAnswer = { wrong: Wrong } | { command: string; sql: string; count: string; count_argv: string[]; wrong?: undefined };

let last = 0;
export const newId = () => ++last;

/** Every part gets a number. */
export function numbered<N extends Node>(n: N): N {
  return n.kind === "group" ? { ...n, id: newId(), items: n.items.map(numbered) } : { ...n, id: newId() };
}

// ---- fields ----

/** What a field is called on the page. */
export function fieldLabel(name: string, applet: string): string {
  const made = /^(ext|dirname|basename)\(/.exec(name);
  if (made) return maybe(`field.made.${made[1]}`) ?? name;
  return maybe(`field.${applet}.${name}`) ?? maybe(`field.${name}`) ?? name;
}
export const hasLabel = (name: string, applet: string) => fieldLabel(name, applet) !== name;

/** In a list: with its name in SQL, unless that says the same. */
export function fieldChoice(name: string, applet: string): string {
  const l = fieldLabel(name, applet);
  return l.toLowerCase() === name.toLowerCase() || name.endsWith(")") ? l : `${l} · ${name}`;
}

/** The values a field can have, when they are few: value and word. */
export function choicesOf(name: string, applet: string): [string, string][] {
  const set: Record<string, string[]> = {
    change: ["added", "removed", "changed"],
    netid: ["tcp", "udp"],
    "ps.state": ["R", "S", "I", "D", "T", "Z"],
    "ss.state": ["LISTEN", "ESTAB", "TIME-WAIT", "CLOSE-WAIT", "UNCONN"],
    "find.kind": ["file", "dir", "symlink", "fifo", "socket", "block", "char"],
    "ls.kind": ["file", "dir", "symlink", "fifo", "socket", "block", "char"],
    "du.kind": ["file", "dir", "symlink"],
  };
  const key = `${applet}.${name}` in set ? `${applet}.${name}` : name;
  return (Object.hasOwn(set, key) ? set[key] : []).map((v) => [v, maybe(`choice.${key}.${v}`) ?? maybe(`choice.${name}.${v}`) ?? v]);
}

const TEXT: Op[] = ["contains", "not_contains", "starts", "not_starts", "ends", "not_ends", "is", "is_not", "one_of", "not_one_of", "matches", "not_matches"];
const NUMBER: Op[] = ["more", "at_least", "less", "at_most", "between", "is", "is_not"];
const ANY: Op[] = ["has_value", "has_none"];
const NEGATIVE = new Set<Op>(["not_contains", "not_starts", "not_ends", "is_not", "not_one_of", "not_matches"]);

/** What can be asked of a field. */
export function opsOf(f: Field | undefined, choices: boolean): Op[] {
  switch (f?.kind) {
    case "text":
      return [...(choices ? (["is", "is_not", "one_of", "not_one_of"] as Op[]) : TEXT), ...ANY];
    case "list":
      return [...TEXT.filter((o) => !["is", "is_not", "one_of", "not_one_of"].includes(o)), ...ANY];
    case "number":
      return [...NUMBER, "one_of", ...ANY];
    case "real":
      return [...NUMBER, ...ANY];
    case "duration":
      return ["more", "at_least", "less", "at_most", "between", ...ANY];
    case "time":
      return ["in_last", "not_in_last", "since", "before", "between", ...ANY];
    case "yes_no":
      return ["yes", "no", ...ANY];
    default:
      return ANY;
  }
}
export const isNegative = (o: Op) => NEGATIVE.has(o);
export const takesCase = (c: Cond, f: Field | undefined, choices: boolean) =>
  !choices && TEXT.includes(c.op) && (f?.kind === "text" || (f?.kind === "list" && !["is", "is_not"].includes(c.op)));

/** How many values: `list` for any number. */
export const valuesOf = (o: Op): 0 | 1 | 2 | "list" =>
  ["yes", "no", "has_value", "has_none"].includes(o) ? 0 : o === "between" ? 2 : o === "one_of" || o === "not_one_of" ? "list" : 1;

/** A new condition for a field, as a person most often wants it. */
export function newCond(f: Field, applet: string): Cond {
  const choices = choicesOf(f.name, applet);
  let op = opsOf(f, choices.length > 0)[0];
  if (f.name.startsWith("ext(")) op = "one_of";
  return shaped({ id: newId(), kind: "cond", field: f.name, op, values: [], any_case: choices.length === 0, unknown: true }, f, applet);
}

/** After a change of the field or of what is asked: keeps the values that still fit. */
export function shaped(c: Cond, f: Field | undefined, applet: string): Cond {
  const choices = choicesOf(c.field, applet);
  const op = opsOf(f, choices.length > 0).includes(c.op) ? c.op : opsOf(f, choices.length > 0)[0];
  const n = valuesOf(op);
  const time = op === "in_last" || op === "not_in_last";
  const kind: Kind = time ? "duration" : (f?.kind ?? "text");
  const fits = (v: Val) =>
    "param" in v ? n === 1
    : "text" in v ? (kind === "text" || kind === "list") && (choices.length === 0 || choices.some((x) => x[0] === v.text))
    : "time" in v ? kind === "time"
    : kind === "number" || kind === "real" ? !/[smhdw]$/.test(v.number)
    : kind === "duration" && /[smhdw]$/.test(v.number);
  const empty = (): Val =>
    kind === "time" ? { time: "" }
    : kind === "duration" ? { number: time ? "7d" : "" }
    : kind === "number" || kind === "real" ? { number: "" }
    : { text: choices.length && n === 1 ? choices[0][0] : "" };
  const values = c.values.filter(fits);
  if (n === "list") return { ...c, op, values: values.filter((v) => !isBlank(v)) };
  while (values.length < n) values.push(empty());
  return { ...c, op, values: values.slice(0, n) };
}

// ---- values ----

export const isBlank = (v: Val) => ("param" in v ? false : "text" in v ? v.text === "" : "time" in v ? v.time === "" : !/\d/.test(v.number));

/** "100M" -> 100 and M; "7d" -> 7 and d. */
export function splitNumber(s: string): [string, string] {
  const m = /^(-?[\d.]*)(.*)$/.exec(s)!;
  return [m[1], m[2]];
}
export const SIZE_UNITS = ["", "K", "M", "G", "T"];
export const TIME_UNITS = ["s", "m", "h", "d", "w"];

/** The units a number of this field can have. */
export function unitsOf(f: Field | undefined, op: Op): string[] {
  if (op === "in_last" || op === "not_in_last") return ["m", "h", "d", "w"];
  if (f?.kind === "duration") return TIME_UNITS;
  const shown: Shown = { name: f?.name ?? "", type: f?.kind === "number" ? "U64" : "Str", doc: f?.doc };
  return f?.kind === "number" && kindOf(shown.name, shown) === "bytes" ? SIZE_UNITS : [];
}
export const unitLabel = (u: string) => maybe(`unit.${u || "B"}`) ?? u;

/** Words with commas between them; `\,` is a comma in one. */
export const joinList = (v: string[]) => v.map((x) => x.replace(/[\\,]/g, "\\$&")).join(", ");
export function splitList(s: string, field: string): string[] {
  const out = [...s.matchAll(/((?:\\.|[^,\\])*)(?:,|\\?$)/gs)].map((m) => m[1].trim().replace(/\\(.)/gs, "$1"));
  return [...new Set(out.map((x) => (field.startsWith("ext(") ? x.replace(/^\*?\./, "") : x)).filter((x) => x !== ""))];
}

const two = (n: number) => String(n).padStart(2, "0");
/** This computer's distance from UTC on that day: "+05:30". */
export function offsetOn(day: string, minutes = -new Date(`${day}T00:00:00`).getTimezoneOffset()): string {
  const m = Math.abs(minutes);
  return `${minutes < 0 ? "-" : "+"}${two(Math.floor(m / 60))}:${two(m % 60)}`;
}
const START = " 00:00";
const END = " 23:59:59.999999999";
/** A day as SQL has it: from its start, or (the second of "between") to its end, here. */
export const timeOf = (day: string, end: boolean, offset?: string): string => (day ? `${day}${end ? END : START}${offset ?? offsetOn(day)}` : "");
/** The day of a time that this page wrote; null for another, which is shown as it is. */
export function dayOf(time: string, end: boolean, offset?: string): string | null {
  if (time === "") return "";
  const day = time.slice(0, 10);
  return /^\d{4}-\d\d-\d\d$/.test(day) && time === timeOf(day, end, offset) ? day : null;
}

// ---- the tree ----

export function find(n: Node, id: number): Node | undefined {
  if (n.id === id) return n;
  if (n.kind !== "group") return undefined;
  for (const i of n.items) {
    const f = find(i, id);
    if (f) return f;
  }
}

/** Puts something else in the place of one part; null takes it away. */
export function change(root: Group, id: number, f: (n: Node) => Node | null): Group {
  const go = (n: Node): Node | null => (n.id === id ? f(n) : n.kind === "group" ? { ...n, items: n.items.map(go).filter((x) => x !== null) } : n);
  const r = go(root);
  return r?.kind === "group" ? r : { ...root, items: [] };
}

/** Whether a condition says something already. */
export function isReady(c: Cond): boolean {
  const n = valuesOf(c.op);
  return n === "list" ? c.values.some((v) => !isBlank(v)) : c.values.length === n && !c.values.some(isBlank);
}

/** The filter without the parts that do not say anything yet. */
export function ready(root: Group): Group {
  const go = (n: Node): Node | null => {
    if (n.kind === "cond") return isReady(n) ? n : null;
    if (n.kind === "sql") return n;
    const items = n.items.map(go).filter((x) => x !== null);
    return items.length || n === root ? { ...n, items } : null;
  };
  return go(root) as Group;
}

/** The part that the server means. */
export function at(root: Group, path: number[]): number | undefined {
  let n: Node = root;
  for (const i of path) {
    if (n.kind !== "group" || !n.items[i]) return undefined;
    n = n.items[i];
  }
  return n.id;
}

export const depth = (root: Group, id: number): number => {
  const go = (n: Node, d: number): number => (n.id === id ? d : n.kind === "group" ? Math.max(-1, ...n.items.map((i) => go(i, d + 1))) : -1);
  return go(root, 0);
};

// ---- in words ----

/** A value of the form: its label and what it is now. */
export type FormValue = (name: string) => { label: string; value: string } | undefined;

const UNIT = { s: "second", m: "minute", h: "hour", d: "day", w: "week" } as Record<string, string>;
function numberWords(s: string): string {
  const [n, u] = splitNumber(s);
  if (Object.hasOwn(UNIT, u)) return new Intl.NumberFormat("en", { style: "unit", unit: UNIT[u], unitDisplay: "long" }).format(Number(n));
  return u === "" ? n : `${n} ${unitLabel(u)}`;
}

export function say(n: Node, applet: string, form: FormValue, top = false): string {
  if (n.kind === "sql") return t("say.sql", { text: n.text });
  if (n.kind === "group") {
    const parts = n.items.map((i) => say(i, applet, form));
    if (parts.length === 0) return t("say.everything");
    if (n.join === "none") return t("say.none", { list: list(parts, "disjunction") });
    if (parts.length === 1) return parts[0];
    const s = list(parts, n.join === "all" ? "conjunction" : "disjunction");
    return top ? s : t("say.brackets", { group: s });
  }
  const choices = choicesOf(n.field, applet);
  const word = (v: Val, second: boolean): string => {
    if ("param" in v) {
      const p = form(v.param);
      const known = p && (/^\d+[KMGTsmhdw]$/.test(p.value) ? numberWords(p.value) : /^\d+$/.test(p.value) ? p.value : `“${p.value}”`);
      return known ?? v.param;
    }
    if ("text" in v) return choices.find((c) => c[0] === v.text)?.[1] ?? `“${v.text}”`;
    return "time" in v ? (dayOf(v.time, second) ?? v.time) : numberWords(v.number);
  };
  const several = valuesOf(n.op) === "list";
  const said = fill(t(`say.${n.op}` as Key), {
    field: fieldLabel(n.field, applet),
    a: several ? list(n.values.map((v) => word(v, false)), "disjunction") : n.values[0] ? word(n.values[0], false) : "",
    b: n.values[1] ? word(n.values[1], true) : "",
  });
  return n.unknown && isNegative(n.op) ? t("say.unknown", { condition: said }) : said;
}

/** How a field is sorted, in words. */
export const direction = (kind: Kind | undefined, desc: boolean) =>
  t(`filter.${desc ? "down" : "up"}.${kind === "time" ? "time" : kind === "text" || kind === "list" ? "text" : "number"}` as Key);

export function sayFilter(f: Filter, fields: Field[], applet: string, form: FormValue): string {
  const out = [say(ready(f.root), applet, form, true)];
  for (const s of f.sort) {
    if ("by" in s) out.push(t("say.sorted", { field: fieldLabel(s.by.field, applet), direction: direction(fields.find((x) => x.name === s.by.field)?.kind, s.by.desc) }));
  }
  if (f.limit) {
    const v = "param" in f.limit ? form(f.limit.param)?.value : "number" in f.limit ? f.limit.number : "";
    if (v) out.push(t("say.limit", { n: v }));
  }
  const s = out.join("; ");
  return s.charAt(0).toUpperCase() + s.slice(1) + ".";
}

export function sayMatches(n: number, limit: number | null): string {
  const matches = plural(n) === "one" ? t("filter.matches.one") : t("filter.matches.other", { n: n.toLocaleString("en") });
  return limit !== null && limit < n ? t("filter.matches.first", { matches, limit }) : matches;
}

export const sayWrong = (w: Wrong) => {
  const text = maybe(`wrong.${w.code}`);
  return text ? fill(text, { why: w.why }) : t("wrong.other", { why: w.why });
};
