// A result as a file to download (tested by test/exports.test.ts). The rows are the ones on
// the screen: filtered, and in the order they are sorted.

import { toCsv } from "./format.ts";

export type Cell = (v: unknown, col: string) => string;
type Rows = Record<string, unknown>[];

export interface Format {
  id: string;
  label: string;
  hint: string;
  ext: string;
  mime: string;
  make: (columns: string[], rows: Rows, cell: Cell, title: string) => string;
}

/** Tabs and line ends inside a value would break the table: they become spaces. */
const flat = (s: string) => s.replace(/[\t\r\n]+/g, " ");

export function toTsv(columns: string[], rows: Rows, cell: Cell): string {
  return [columns, ...rows.map((r) => columns.map((c) => cell(r[c], c)))].map((l) => l.map(flat).join("\t")).join("\n") + "\n";
}

/** Only the columns shown, in their order; the values as gvnix gave them. */
const picked = (columns: string[], r: Record<string, unknown>) => Object.fromEntries(columns.map((c) => [c, r[c] ?? null]));

export const toJson = (columns: string[], rows: Rows) => JSON.stringify(rows.map((r) => picked(columns, r)), null, 2) + "\n";

export const toJsonLines = (columns: string[], rows: Rows) => rows.map((r) => JSON.stringify(picked(columns, r)) + "\n").join("");

export function toMarkdown(columns: string[], rows: Rows, cell: Cell): string {
  const esc = (s: string) => flat(s).replace(/([\\|`*_<>[\]])/g, "\\$1");
  const line = (cells: string[]) => `| ${cells.join(" | ")} |`;
  return [line(columns.map(esc)), line(columns.map(() => "---")), ...rows.map((r) => line(columns.map((c) => esc(cell(r[c], c)))))].join("\n") + "\n";
}

export function toHtml(columns: string[], rows: Rows, cell: Cell, title: string): string {
  const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  const row = (tag: string, cells: string[]) => `<tr>${cells.map((c) => `<${tag}>${esc(c)}</${tag}>`).join("")}</tr>`;
  return `<!doctype html>
<html><head><meta charset="utf-8"><title>${esc(title)}</title>
<style>body{font:14px system-ui,sans-serif;margin:2em}table{border-collapse:collapse}th,td{border:1px solid #ccc;padding:4px 8px;text-align:left}th{background:#eee}</style>
</head><body><h1>${esc(title)}</h1>
<table><thead>${row("th", columns)}</thead><tbody>
${rows.map((r) => row("td", columns.map((c) => cell(r[c], c)))).join("\n")}
</tbody></table></body></html>
`;
}

/** For Excel: it needs the mark in front to read accents, and would run a text that starts like a
 *  formula (a file may be named `=…`), so such a text gets a `'`. */
export function toExcelCsv(columns: string[], rows: Rows, cell: Cell): string {
  const safe: Cell = (v, c) => {
    const s = cell(v, c);
    return typeof v !== "number" && /^[=+\-@\t\r]/.test(s) ? `'${s}` : s;
  };
  return "\ufeff" + toCsv(columns, rows, safe);
}

export const toText = (columns: string[], rows: Rows, cell: Cell) => rows.map((r) => columns.map((c) => cell(r[c], c)).join("\t") + "\n").join("");

/** Gives the browser a file to save. */
export function saveFile(name: string, mime: string, text: string) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([text], { type: `${mime};charset=utf-8` }));
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

export const FORMATS: Format[] = [
  { id: "excel", label: "Excel (CSV)", hint: "opens with a double click", ext: "csv", mime: "text/csv", make: toExcelCsv },
  { id: "csv", label: "CSV", hint: "for other programs and scripts", ext: "csv", mime: "text/csv", make: (c, r, f) => toCsv(c, r, f) },
  { id: "tsv", label: "TSV", hint: "values between tabs", ext: "tsv", mime: "text/tab-separated-values", make: toTsv },
  { id: "json", label: "JSON", hint: "one list", ext: "json", mime: "application/json", make: toJson },
  { id: "jsonl", label: "JSON Lines", hint: "one object per line, as --emit jsonl", ext: "jsonl", mime: "application/x-ndjson", make: toJsonLines },
  { id: "md", label: "Markdown", hint: "for a ticket or a wiki", ext: "md", mime: "text/markdown", make: toMarkdown },
  { id: "html", label: "Web page", hint: "to print or to mail", ext: "html", mime: "text/html", make: toHtml },
];

/** A text command's lines are best saved as they are. */
export const TEXT: Format = { id: "txt", label: "Text", hint: "the lines as they are", ext: "txt", mime: "text/plain", make: toText };
