// R1/H2: the result: a sortable, filterable table (rows or text lines), its status, the
// command's messages (stderr), and the result as a file in several formats.

import { maybe, t } from "./i18n";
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
import { compareValues, count, formatValue, isNumericKind, kindOf, madeKinds, seconds, firstMessages, summarizeStderr, type Field, type Kind } from "./format";
import { FORMATS, saveFile, TEXT, type Cell, type Format } from "./exports";
import type { Row } from "./ndjson";
import type { RunState, Tab } from "./tabs";
import { Download, FileIcon, Lock, Search, Trash } from "./icons";
import { fileKindOf, iconColumn } from "./fileKind";
import { markOf, type Deleted } from "./deleting";
import { DeleteDialog, DeletedNotice } from "./DeleteDialog";

const features = tableFeatures({ rowSortingFeature, sortedRowModel: createSortedRowModel(), sortFns });
const PAGE = 2000;

/** A column's title: the field's name in the page's words (it stays in the tooltip). */
const label = (name: string, applet: string) => maybe(`field.${applet}.${name}`) ?? maybe(`field.${name}`) ?? name.charAt(0).toUpperCase() + name.slice(1).replace(/_/g, " ");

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

type OnDeleted = (run: string, files: Deleted[], forGood: boolean) => void;

export function ResultView({ tab, result: r, onDeleted, onIndexes }: { onIndexes: () => void; tab: Tab; result: RunState | undefined; onDeleted: OnDeleted }) {
  const fields = useFields(tab, r);
  const [filter, setFilter] = useState("");
  const [sorting, setSorting] = useState<SortingState>([]);
  const [limit, setLimit] = useState(PAGE);

  // the files selected for deletion, by path; a new run starts with none
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [asking, setAsking] = useState(false);
  useEffect(() => {
    setPicked(new Set());
    setAsking(false);
  }, [r?.started]);

  const text = r?.output === "text";
  const columns = r?.columns ?? [];
  const argv = r?.argv;
  const kinds = useMemo(() => {
    const made = madeKinds(argv ?? [], fields);
    const m = new Map<string, Kind>();
    for (const c of columns) m.set(c, text ? "text" : (made.get(c) ?? kindOf(c, fields.get(c))));
    return m;
  }, [columns, fields, text, argv]);

  const withIcon = useMemo(() => (text ? undefined : iconColumn(columns, kinds, fields)), [text, columns, kinds, fields]);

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
            <span title={f?.doc ? `${c}: ${f.doc}` : c}>{text ? "Line" : label(c, r?.argv[0] ?? "")}</span>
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
    const base = (tab.kind === "snippet" ? tab.key!.split(":").pop()! : (r.argv[0] ?? "result")).replace(/[^A-Za-z0-9._-]+/g, "-");
    saveFile(`${base}.${f.ext}`, f.mime, make(f));
  };
  const copy = () => navigator.clipboard.writeText(make(text ? TEXT : FORMATS.find((f) => f.id === "tsv")!));

  const visible = all.slice(0, limit);
  const mark = (row: Row) => (r.protected && !r.running ? markOf(row, r.argv, r.protected) : null);
  const marks = r.protected && !r.running ? visible.map((row) => mark(row.original)) : [];
  const free = visible.filter((row, i) => marks[i] === "file" && !gone(r, row.original)).map((row) => row.original.path as string);
  // the server takes 1,000 in one go
  const some = free.slice(0, 1000);
  const choosing = marks.some((m) => m !== null);
  const allPicked = some.length > 0 && some.every((p) => picked.has(p));
  const bytes = rows.reduce((n, row) => n + (picked.has(row.path as string) && typeof row.size === "number" ? row.size : 0), 0);
  const pick = (paths: string[], on: boolean) =>
    setPicked((old) => {
      const s = new Set(old);
      for (const p of paths) if (on) s.add(p); else s.delete(p);
      return s;
    });
  const comparing = r.argv.some((a) => a.startsWith("--diff=") || a === "--diff") || (r.argv[0] === "snapshot" && r.argv[1] === "diff");

  return (
    <section className="h2">
      <div className="result-bar">
        <Status r={r} />
        {tab.kind === "snippet" && r.from !== undefined && r.from !== (tab.edited ?? "") && <span className="muted small">{t("filter.stale")}</span>}
        <span className="spacer" />
        {rows.length > 0 && (
          <>
            <label className="search small">
              <Search size={13} />
              <input type="search" placeholder="Search the result" value={filter} onChange={(e) => setFilter(e.target.value)} aria-label="Show only rows containing" />
            </label>
            <span className="muted small">{needle ? `${count(shown.length)} of ${count(rows.length)} match` : ""}</span>
            <DownloadMenu formats={formats} onPick={download} onCopy={copy} />
          </>
        )}
      </div>
      <Notices r={r} onIndexes={onIndexes} />
      <Messages key={r.started} r={r} />
      <DeletedNotice deleted={r.deleted} />
      {picked.size > 0 && (
        <div className="pick-bar">
          <b>
            {count(picked.size)} {picked.size === 1 ? "file" : "files"} selected
          </b>
          {bytes > 0 && <span>{formatValue(bytes, "bytes")}</span>}
          <span className="spacer" />
          <button type="button" className="secondary small" onClick={() => setPicked(new Set())}>
            Select none
          </button>
          <button type="button" className="secondary small" onClick={() => setAsking(true)}>
            <Trash size={13} /> Delete…
          </button>
        </div>
      )}
      {asking && r.id && (
        <DeleteDialog
          run={r.id}
          paths={[...picked]}
          onClose={() => setAsking(false)}
          onDone={(files, forGood) => {
            setAsking(false);
            setPicked(new Set());
            onDeleted(r.id!, files, forGood);
          }}
        />
      )}
      <div className="table-wrap">
        {r.error ? null : rows.length === 0 ? (
          <p className="empty-state">{r.running && r.waiting !== undefined ? "Other questions are running. This one starts by itself." : r.running ? "Waiting for the first results…" : r.cancelled ? "Cancelled before any results." : r.end && r.end.code === 0 ? (comparing ? "Nothing changed since that snapshot." : "Nothing found.") : ""}</p>
        ) : (
          <table className={"grid" + (text ? " text" : "")}>
            <thead>
              {table.getHeaderGroups().map((hg) => (
                <tr key={hg.id}>
                  {choosing && (
                    <th className="pick">
                      <input
                        type="checkbox"
                        aria-label="Select all files shown, up to 1,000"
                        title="Select all files shown, up to 1,000"
                        checked={allPicked}
                        disabled={free.length === 0}
                        onChange={(e) => pick(some, e.target.checked)}
                      />
                    </th>
                  )}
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
              {visible.map((row, i) => (
                <tr key={row.id} className={gone(r, row.original) ? "gone" : ""}>
                  {choosing && (
                    <td className="pick">
                      {marks[i] === "file" && !gone(r, row.original) ? (
                        <input
                          type="checkbox"
                          aria-label={`Select ${row.original.path}`}
                          checked={picked.has(row.original.path as string)}
                          onChange={(e) => pick([row.original.path as string], e.target.checked)}
                        />
                      ) : marks[i] === "locked" ? (
                        <span title="In a protected folder: nothing is deleted there from this page">
                          <Lock size={13} />
                        </span>
                      ) : null}
                    </td>
                  )}
                  {row.getAllCells().map((c) => {
                    const k = kinds.get(c.column.id) ?? "text";
                    const cls = isNumericKind(k) && k !== "time" ? "num" : k === "path" || k === "mode" || text ? "mono" : k === "time" ? "nowrap" : "";
                    const icon = c.column.id === withIcon ? fileKindOf(row.original, withIcon, fields.get(withIcon), r.argv) : null;
                    return (
                      <td key={c.id} className={icon ? cls + " with-icon" : cls}>
                        {icon && <FileIcon kind={icon} />}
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
      </div>
    </section>
  );
}

/** The file of this row was deleted from here. */
const gone = (r: RunState, row: Row) => typeof row.path === "string" && r.deleted?.[row.path]?.error === null;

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
  if (r.running && r.waiting !== undefined)
    return (
      <span className="status waiting">
        Waiting for its turn{r.waiting > 0 && `, ${r.waiting} before it`} <Elapsed since={r.started} />
      </span>
    );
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
  const nothing = !ok && e.code === 1 && lines.length === 0 && !e.timed_out && !e.stopped;
  return (
    <span className={"status " + (ok || nothing ? "good" : onlyDenied || e.stopped === "limit" || e.truncated ? "" : "bad")}>
      {count(e.rows)} {unit} in {seconds(e.ms)}
      {e.stopped === "limit" || (e.stopped === undefined && e.truncated) ? (
        <> · stopped at the limit</>
      ) : e.stopped === "timeout" || (e.stopped === undefined && e.timed_out) ? (
        <> · stopped after the time limit</>
      ) : onlyDenied ? (
        <> · some places could not be read</>
      ) : (
        !ok && !nothing && !e.timed_out && <> · finished with problems (code {e.code ?? "none"})</>
      )}
    </span>
  );
}

function Notices({ r, onIndexes }: { r: RunState; onIndexes: () => void }) {
  const e = r.end;
  const out: React.ReactNode[] = [];
  if (r.error) out.push(<div key="err" className="notice bad">{r.error}</div>);
  if (r.indexing && e) {
    const made = e.code === 0 && !e.stopped && !e.timed_out;
    out.push(
      <div key="made" className={"notice" + (made ? " good" : " bad")}>
        {made ? (
          <>
            The index <b>{r.indexing}</b> is ready: choose it in “Find files by name”. Below is what it holds.
          </>
        ) : (
          <>The index was not made. If there was one of that name, it is as it was.</>
        )}
      </div>,
    );
  }
  if (e && /no database: run/.test(e.stderr) && r.argv[0] === "locate")
    out.push(
      <div key="noindex" className="notice">
        This command looks in the weekly index, and there is none. Make an index, then use “Find files by name”.{" "}
        <button type="button" className="link-btn" onClick={onIndexes}>
          Make one…
        </button>
      </div>,
    );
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
        Stopped after {r.indexing ? "3 hours" : "5 minutes"}. Try a smaller folder.
      </div>,
    );
  if (e && e.code === 126 && /permission denied by policy/i.test(e.stderr))
    out.push(
      <div key="p" className="notice bad">
        Commands on this page only read. That one would change something on your computer, so it was not allowed.
      </div>,
    );
  return out.length ? <div className="notices">{out}</div> : null;
}

/** What the command said, above its rows, where it is seen: a few lines, the rest on a click. */
function Messages({ r }: { r: RunState }) {
  const e = r.end;
  const [all, setAll] = useState(false);
  if (!e || !e.stderr.trim()) return null;
  const { lines, denied, first } = firstMessages(e.stderr, 3);
  const shown = all ? lines : first;
  const quiet = denied === lines.length;
  return (
    <div className={"messages" + (e.code !== 0 && !quiet ? " bad" : "")}>
      {denied > 0 && (
        <p>
          {count(denied)} {denied === 1 ? "place" : "places"} could not be read (permission denied; normal for other users’ folders).
        </p>
      )}
      {shown.length > 0 && <pre>{shown.join("\n")}</pre>}
      {(all || lines.length > first.length) && (
        <button type="button" className="link-btn small" aria-expanded={all} onClick={() => setAll((a) => !a)}>
          {all ? "Show less" : `Show all ${count(lines.length)} ${lines.length === 1 ? "message" : "messages"}`}
        </button>
      )}
      {all && e.stderr_truncated && <p className="muted small">(messages cut at 64 KiB)</p>}
    </div>
  );
}
