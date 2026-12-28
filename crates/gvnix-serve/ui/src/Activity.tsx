// What was done on this page (owner 2026-12-28): what was deleted, and which questions were
// asked; all of it, or of one category.

import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get } from "./api";
import { count, humanBytes, humanTime } from "./format";

interface Line {
  /** seconds since 1970 */
  time: number;
  title: string;
  category: string;
  key?: string | null;
}
interface DeletedLine extends Line {
  how: string;
  what?: string;
  path: string;
  size?: number | null;
  error?: string | null;
}
interface RunLine extends Line {
  applet: string;
  rows: number;
  code: number | null;
}

const PAGE = 200;

export function Activity({ category, categories, onCategory }: { category: string; categories: { id: string; title: string }[]; onCategory: (c: string) => void }) {
  const q = useQuery({ queryKey: ["activity"], queryFn: () => get<{ deleted: DeletedLine[]; runs: RunLine[]; most: number; trash: string }>("/api/activity"), staleTime: 0, refetchOnMount: "always" });
  const qc = useQueryClient();
  const [note, setNote] = useState<{ text: string; bad?: boolean } | null>(null);
  const bringBack = async (d: DeletedLine) => {
    try {
      await api("POST", "/api/snippets/restore", { key: d.key });
      setNote({ text: `“${d.path}” is back, under Snippets: User.` });
      await qc.invalidateQueries({ queryKey: ["tree"] });
      await qc.invalidateQueries({ queryKey: ["snippet"] });
    } catch (x) {
      setNote({ text: `“${d.path}”: ${(x as Error).message}`, bad: true });
    }
  };
  const named = [...categories, { id: "command", title: "Typed commands" }, { id: "snapshots", title: "Snapshots" }];
  const title = (id: string) => named.find((c) => c.id === id)?.title ?? "Other";
  const mine = <T extends Line>(l: T[] | undefined) => (l ?? []).filter((x) => category === "" || x.category === category);
  const deleted = mine(q.data?.deleted);
  const runs = mine(q.data?.runs);
  const freed = deleted.reduce((n, d) => n + (d.error ? 0 : (d.size ?? 0)), 0);
  const when = (l: Line) => humanTime(l.time * 1e9);
  return (
    <div className="item-form activity">
      <h1 className="title">Activity</h1>
      <p className="help">What was done on this page. The last {count(q.data?.most ?? 1000)} of each; the values you typed are not kept.</p>
      <div className="params">
        <label className="field" htmlFor="act-cat">
          <span>Category</span>
          <select id="act-cat" value={category} onChange={(e) => onCategory(e.target.value)}>
            <option value="">All</option>
            {named.map((c) => (
              <option key={c.id} value={c.id}>
                {c.title}
              </option>
            ))}
          </select>
        </label>
      </div>
      {q.isPending && <p className="muted">Loading…</p>}
      {q.isError && <p className="error">{(q.error as Error).message}</p>}
      {q.data && (
        <>
          {note && <p className={note.bad ? "error" : "ok"}>{note.text}</p>}
          <h2>Deleted{freed > 0 ? ` (${humanBytes(freed)} in all)` : ""}</h2>
          {deleted.length === 0 ? (
            <p className="muted">Nothing was deleted.</p>
          ) : (
            <div className="log-list">
              <table className="grid">
                <thead>
                  <tr>
                    <th>When</th>
                    <th>What</th>
                    <th className="num">Size</th>
                    <th>Result</th>
                    <th>From</th>
                  </tr>
                </thead>
                <tbody>
                  {deleted.slice(0, PAGE).map((d, i) => (
                    <tr key={i}>
                      <td className="nowrap">{when(d)}</td>
                      <td className="mono">{d.what && d.what !== "file" ? `${d.what} ${d.path}` : d.path}</td>
                      <td className="num">{d.size == null ? "" : humanBytes(d.size)}</td>
                      <td>{d.error ? <span className="error">Kept: {d.error}</span> : d.how === "trash" ? `Moved to the ${q.data.trash}` : d.what === "snippet" && d.key ? <button type="button" className="link-btn small" onClick={() => bringBack(d)}>Bring back</button> : "Deleted permanently"}</td>
                      <td>{d.title && d.key && d.what === "file" ? d.title : title(d.category)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {deleted.length > PAGE && <p className="muted small">The last {count(PAGE)} of {count(deleted.length)}.</p>}
          <h2>Questions asked</h2>
          {runs.length === 0 ? (
            <p className="muted">None.</p>
          ) : (
            <div className="log-list">
              <table className="grid">
                <thead>
                  <tr>
                    <th>When</th>
                    <th>Question</th>
                    <th>Category</th>
                    <th>Command</th>
                    <th className="num">Rows</th>
                    <th>Result</th>
                  </tr>
                </thead>
                <tbody>
                  {runs.slice(0, PAGE).map((r, i) => (
                    <tr key={i}>
                      <td className="nowrap">{when(r)}</td>
                      <td>{r.title}</td>
                      <td>{title(r.category)}</td>
                      <td className="mono">{r.applet}</td>
                      <td className="num">{count(r.rows)}</td>
                      <td>{r.code === 0 ? "" : r.code === null ? "stopped" : `code ${r.code}`}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {runs.length > PAGE && <p className="muted small">The last {count(PAGE)} of {count(runs.length)}.</p>}
        </>
      )}
    </div>
  );
}
