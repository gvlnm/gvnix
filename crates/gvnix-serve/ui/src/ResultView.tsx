// R1/H2: the result: a sortable, filterable table (rows or text lines), its status, the
// command's messages (stderr), and the result as a file in several formats.

import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  useTable,
  tableFeatures,
  rowSortingFeature,
  createSortedRowModel,
  sortFns,
  FlexRender,
  type ColumnDef,
  type SortingState,
} from "@tanstack/react-table";
import { get, snippetUrl, type SnippetInfo } from "./api";
import { compareValues, count, formatValue, isNumericKind, kindOf, seconds, summarizeStderr, type Field, type Kind } from "./format";
import { FORMATS, TEXT, type Cell, type Format } from "./exports";
import type { Row } from "./ndjson";
import type { RunState, Tab } from "./tabs";
import { Download, Search } from "./icons";

const features = tableFeatures({ rowSortingFeature, sortedRowModel: createSortedRowModel(), sortFns });
const PAGE = 2000;

/** Friendlier column titles for the common fields (the field name stays in the tooltip). */
const LABEL: Record<string, string> = {
  pcpu: "CPU %",
  pmem: "Memory %",
  use_pct: "Used %",
  iuse_pct: "Inodes used %",
  rss: "Memory",
  vsz: "Virtual memory",
  comm: "Program",
  args: "Command line",
  mtime: "Modified",
  atime: "Last read",
  ctime: "Status changed",
  btime: "Created",
  avail: "Available",
  grew: "Grew by",
  old: "Before",
  new: "Now",
  fstype: "Type",
  mode_str: "Permissions",
  cputime: "CPU time",
  start: "Started",
  pid: "PID",
  ppid: "Parent PID",
  local_addr: "Address",
  local_port: "Port",
  netid: "Protocol",
  buff_cache: "Buffers + cache",
  up_secs: "Up (seconds)",
  line: "Line",
};
const label = (name: string) => LABEL[name] ?? name.charAt(0).toUpperCase() + name.slice(1).replace(/_/g, " ");

function useFields(tab: Tab, r: RunState | undefined): Map<string, Field> {
  // the start event carries the fields; before a run (or from an older server), the snippet's
  const snip = useQuery({
    queryKey: ["snippet", tab.key ?? ""],
    queryFn: () => get<SnippetInfo>(snippetUrl(tab.key!)),
    enabled: tab.kind === "snippet",
  });
  const d = r?.fields ?? (tab.kind === "snippet" ? snip.data?.fields : null);
  return useMemo(() => new Map((d?.schema?.fields ?? []).map((f) => [f.name, f])), [d]);
}

function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(t);
  }, []);
  return <>{seconds(now - since)}</>;
}

export function ResultView({ tab, result: r }: { tab: Tab; result: RunState | undefined }) {
  const fields = useFields(tab, r);
  const [filter, setFilter] = useState("");
  const [sorting, setSorting] = useState<SortingState>([]);
  const [limit, setLimit] = useState(PAGE);

  const text = r?.output === "text";
  const columns = r?.columns ?? [];
  const kinds = useMemo(() => {
    const m = new Map<string, Kind>();
    for (const c of columns) m.set(c, text ? "text" : kindOf(c, fields.get(c)));
    return m;
  }, [columns, fields, text]);

  const rows = r?.rows ?? [];
  const needle = filter.trim().toLowerCase();
  const shown = useMemo(() => {
    if (!needle) return rows;
    return rows.filter((row) =>
      columns.some((c) => {
        const v = row[c];
        if (v === null || v === undefined) return false;
        const k = kinds.get(c) ?? "text";
        return formatValue(v, k).toLowerCase().includes(needle) || (typeof v !== "object" && String(v).toLowerCase().includes(needle));
      }),
    );
  }, [rows, columns, kinds, needle]);

  const defs = useMemo<ColumnDef<typeof features, Row, any>[]>(
    () =>
      columns.map((c) => {
        const k = kinds.get(c) ?? "text";
        const f = fields.get(c);
        return {
          id: c,
          accessorFn: (row: Row) => row[c],
          header: () => (
            <span title={f?.doc ? `${c}: ${f.doc}` : c}>{text ? "Line" : label(c)}</span>
          ),
          cell: (info: { getValue: () => unknown }) => formatValue(info.getValue(), k),
          sortFn: (a: { getValue: (id: string) => unknown }, b: { getValue: (id: string) => unknown }, id: string) =>
            compareValues(a.getValue(id), b.getValue(id)),
          sortDescFirst: isNumericKind(k),
        } as ColumnDef<typeof features, Row, any>;
      }),
    [columns, kinds, fields, text],
  );

  const table = useTable({ features, columns: defs, data: shown, state: { sorting }, onSortingChange: setSorting });

  if (!r) {
    return (
      <section className="h2 empty-state">
        <p>Press <b>Run</b> to see the result here.</p>
      </section>
    );
  }

  const all = table.getRowModel().rows;
  const formats = text ? [TEXT, ...FORMATS] : FORMATS;
  const make = (f: Format) => {
    const cell: Cell = (v, c) => {
      const k = kinds.get(c) ?? "text";
      // sizes and counts stay raw numbers (a spreadsheet can sum them); times readable
      if (k === "time" || k === "dur" || k === "mode" || k === "list") return formatValue(v, k);
      if (v === null || v === undefined) return "";
      return typeof v === "object" ? JSON.stringify(v) : String(v);
    };
    return f.make(columns, all.map((row) => row.original), cell, tab.title);
  };
  const download = (f: Format) => {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([make(f)], { type: `${f.mime};charset=utf-8` }));
    const base = (tab.kind === "snippet" ? tab.key!.split(":").pop()! : (r.argv[0] ?? "result")).replace(/[^A-Za-z0-9._-]+/g, "-");
    a.download = `${base}.${f.ext}`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  };
  const copy = () => navigator.clipboard.writeText(make(text ? TEXT : FORMATS.find((f) => f.id === "tsv")!));

  const visible = all.slice(0, limit);
  const comparing = r.argv.some((a) => a.startsWith("--diff=") || a === "--diff") || (r.argv[0] === "snapshot" && r.argv[1] === "diff");

  return (
    <section className="h2">
      <div className="result-bar">
        <Status r={r} />
        <span className="spacer" />
        {rows.length > 0 && (
          <>
            <label className="search small">
              <Search size={13} />
              <input type="search" placeholder="Filter" value={filter} onChange={(e) => setFilter(e.target.value)} aria-label="Show only rows containing" />
            </label>
            <span className="muted small">{needle ? `${count(shown.length)} of ${count(rows.length)} match` : ""}</span>
            <DownloadMenu formats={formats} onPick={download} onCopy={copy} />
          </>
        )}
      </div>
      <Notices r={r} />
      <div className="table-wrap">
        {r.error ? null : rows.length === 0 ? (
          <p className="empty-state">{r.running ? "Waiting for the first results…" : r.cancelled ? "Cancelled before any results." : r.end && r.end.code === 0 ? (comparing ? "Nothing changed since that snapshot." : "Nothing found.") : ""}</p>
        ) : (
          <table className={"grid" + (text ? " text" : "")}>
            <thead>
              {table.getHeaderGroups().map((hg) => (
                <tr key={hg.id}>
                  {hg.headers.map((h) => {
                    const s = h.column.getIsSorted();
                    const k = kinds.get(h.column.id) ?? "text";
                    return (
                      <th
                        key={h.id}
                        className={(isNumericKind(k) && k !== "time" ? "num " : "") + "sortable"}
                        onClick={h.column.getToggleSortingHandler()}
                        aria-sort={s === "asc" ? "ascending" : s === "desc" ? "descending" : "none"}
                      >
                        <FlexRender header={h} />
                        <span className="sort">{s === "asc" ? "▲" : s === "desc" ? "▼" : ""}</span>
                      </th>
                    );
                  })}
                </tr>
              ))}
            </thead>
            <tbody>
              {visible.map((row) => (
                <tr key={row.id}>
                  {row.getAllCells().map((c) => {
                    const k = kinds.get(c.column.id) ?? "text";
                    const cls = isNumericKind(k) && k !== "time" ? "num" : k === "path" || k === "mode" || text ? "mono" : k === "time" ? "nowrap" : "";
                    return (
                      <td key={c.id} className={cls}>
                        <FlexRender cell={c} />
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {all.length > limit && (
          <div className="more">
            Showing {count(limit)} of {count(all.length)} rows.{" "}
            <button className="secondary small" onClick={() => setLimit((l) => l + PAGE)}>
              Show {count(Math.min(PAGE, all.length - limit))} more
            </button>
          </div>
        )}
        <Messages r={r} />
      </div>
    </section>
  );
}

/** The formats to save the result in; closes on a choice, Escape, or a click elsewhere. */
function DownloadMenu({ formats, onPick, onCopy }: { formats: Format[]; onPick: (f: Format) => void; onCopy: () => Promise<void> }) {
  const [open, setOpen] = useState(false);
  const [said, setSaid] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);
  const say = (t: string) => {
    setSaid(t);
    setTimeout(() => setSaid(""), 2000);
  };
  return (
    <div className="menu-box" ref={box}>
      <span className="muted small" role="status">{said}</span>
      <button className="secondary small" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)} title="Save these rows as a file, or copy them">
        <Download size={13} /> Download ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          {formats.map((f) => (
            <button key={f.id} role="menuitem" onClick={() => { setOpen(false); onPick(f); }}>
              <b>{f.label}</b> <span className="muted">{f.hint}</span>
            </button>
          ))}
          <button
            role="menuitem"
            onClick={() => {
              setOpen(false);
              onCopy().then(() => say("Copied"), () => say("The browser did not allow it"));
            }}
          >
            <b>Copy</b> <span className="muted">to paste into a table or a text</span>
          </button>
        </div>
      )}
    </div>
  );
}

function Status({ r }: { r: RunState }) {
  if (r.running)
    return (
      <span className="status running">
        <span className="spinner" aria-hidden="true" /> Running… <Elapsed since={r.started} /> · {count(r.rows.length)} {r.output === "text" ? "lines" : "rows"} so far
      </span>
    );
  if (r.error) return <span className="status bad">Not run</span>;
  if (r.cancelled) return <span className="status">Cancelled · {count(r.rows.length)} rows received</span>;
  const e = r.end!;
  const unit = r.output === "text" ? (e.rows === 1 ? "line" : "lines") : e.rows === 1 ? "row" : "rows";
  const ok = e.code === 0;
  // a folder search that met other users' folders still found what it could
  const { lines, denied } = summarizeStderr(e.stderr);
  const onlyDenied = !ok && e.code !== 126 && lines.length > 0 && denied === lines.length;
  return (
    <span className={"status " + (ok ? "good" : onlyDenied || e.stopped === "limit" || e.truncated ? "" : "bad")}>
      {count(e.rows)} {unit} in {seconds(e.ms)}
      {e.stopped === "limit" || (e.stopped === undefined && e.truncated) ? (
        <> · stopped at the limit</>
      ) : e.stopped === "timeout" || (e.stopped === undefined && e.timed_out) ? (
        <> · stopped after the time limit</>
      ) : onlyDenied ? (
        <> · some places could not be read</>
      ) : (
        !ok && !e.timed_out && <> · finished with problems (code {e.code ?? "none"})</>
      )}
    </span>
  );
}

function Notices({ r }: { r: RunState }) {
  const e = r.end;
  const out: React.ReactNode[] = [];
  if (r.error) out.push(<div key="err" className="notice bad">{r.error}</div>);
  if (r.saving && e) {
    // some places it could not read (code 1) do not stop a snapshot
    const kept = (e.code === 0 || e.code === 1) && !e.stopped && !e.timed_out && !e.stderr.includes("--snapshot");
    out.push(
      <div key="saved" className={"notice" + (kept ? " good" : " bad")}>
        {kept ? (
          <>
            Saved as the snapshot <b>{r.saving}</b>. Below is what it holds{e.rows >= 1000 ? " (the first 1,000 rows)" : ""}. Later, choose it to see what changed.
          </>
        ) : (
          <>The snapshot was not saved.</>
        )}
      </div>,
    );
  }
  if (e?.stopped === "limit" || (e?.stopped === undefined && e?.truncated))
    out.push(
      <div key="t" className="notice">
        Showing the first {count(e.rows)} rows only. Narrow it down (a smaller folder, a larger minimum size) to see the rest.
      </div>,
    );
  if (e?.stopped === "timeout" || (e?.stopped === undefined && e?.timed_out))
    out.push(
      <div key="to" className="notice bad">
        Stopped after 5 minutes. Try a smaller folder.
      </div>,
    );
  if (e && e.code === 126 && /permission denied by policy/i.test(e.stderr))
    out.push(
      <div key="p" className="notice bad">
        This playground only reads. That command would change something on your computer, so it was not allowed.
      </div>,
    );
  return out.length ? <div className="notices">{out}</div> : null;
}

function Messages({ r }: { r: RunState }) {
  const e = r.end;
  const [all, setAll] = useState(false);
  if (!e || !e.stderr.trim()) return null;
  const { lines, denied } = summarizeStderr(e.stderr);
  const first = all ? lines : lines.slice(0, 5);
  const summary =
    denied > 0 && denied === lines.length
      ? `${count(denied)} ${denied === 1 ? "place" : "places"} could not be read (permission denied; normal for other users' folders)`
      : `${count(lines.length)} ${lines.length === 1 ? "message" : "messages"} from the command` + (denied ? ` (${count(denied)} “permission denied”, which is normal)` : "");
  return (
    <details className="messages" open={e.code !== 0 && denied < lines.length}>
      <summary>Messages: {summary}</summary>
      <pre>{first.join("\n")}</pre>
      {lines.length > first.length && (
        <button className="link-btn small" onClick={() => setAll(true)}>
          Show all {count(lines.length)} lines
        </button>
      )}
      {e.stderr_truncated && <p className="muted small">(messages cut at 64 KiB)</p>}
    </details>
  );
}
