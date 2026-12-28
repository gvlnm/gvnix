// File indexes (owner 2026-12-28): what "locate" searches. Made, updated and deleted here, for
// people who do not use a terminal.

import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get, type RunBody } from "./api";
import { count, humanBytes, humanTime } from "./format";
import { indexName, type FileIndex } from "./indexNames";
import { fileName } from "./snapshotNames";
import { Play, Stop, Trash } from "./icons";

export const useIndexes = () => useQuery({ queryKey: ["indexes"], queryFn: () => get<{ indexes: FileIndex[] }>("/api/indexes") });

/** The combobox of a search: which index; the newest unless one is chosen. */
export function IndexSelect(p: { id: string; value: string; onChange: (v: string) => void; onIndexes: () => void }) {
  const q = useIndexes();
  const all = q.data?.indexes ?? [];
  if (q.data && all.length === 0)
    return (
      <div>
        No file index yet.{" "}
        <button type="button" className="link-btn" onClick={p.onIndexes}>
          Make one…
        </button>
      </div>
    );
  return (
    <>
      <select id={p.id} value={p.value} onChange={(e) => p.onChange(e.target.value)}>
        <option value="">{all[0] ? `The newest: ${line(all[0])}` : "The newest"}</option>
        {p.value !== "" && !all.some((i) => i.name === p.value) && <option value={p.value}>{p.value} (deleted)</option>}
        {all.map((i) => (
          <option key={i.name} value={i.name}>
            {line(i)}
          </option>
        ))}
      </select>
      <button type="button" className="link-btn small to-indexes" onClick={p.onIndexes}>
        Make or update an index…
      </button>
    </>
  );
}

const line = (i: FileIndex) => `${i.name} — ${i.folder}, ${humanTime(i.created)}`;

export function IndexesForm(p: { values: Record<string, string>; home: string | null; running: boolean; onValues: (v: Record<string, string>) => void; onRun: (b: RunBody) => void; onCancel: () => void }) {
  const qc = useQueryClient();
  const q = useIndexes();
  const all = q.data?.indexes ?? [];
  const [error, setError] = useState<string | null>(null);
  const folder = p.values.folder ?? "~";
  const name = p.values.name ?? indexName(folder, p.home);
  const clean = fileName(name);
  const old = all.find((i) => i.name === clean && i.own);
  const description = p.values.description ?? old?.description ?? "";
  const ok = folder.trim() !== "" && clean !== null;
  const set = (k: string, v: string) => p.onValues({ ...p.values, [k]: v });
  const make = (i: { folder: string; name: string; description: string }, replace: boolean) => {
    setError(null);
    p.onRun({ index: { ...i, replace } });
  };
  const del = async (i: FileIndex) => {
    if (!window.confirm(`Delete the index “${i.name}”? The files it lists stay.`)) return;
    setError(null);
    try {
      await api("DELETE", `/api/indexes?name=${encodeURIComponent(i.name)}`);
    } catch (x) {
      setError((x as Error).message);
    }
    await qc.invalidateQueries({ queryKey: ["indexes"] });
    await qc.invalidateQueries({ queryKey: ["snapshots"] });
  };
  return (
    <form
      className="item-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (ok && !p.running) make({ folder, name: clean!, description }, !!old);
      }}
    >
      <h1 className="title">File indexes</h1>
      <p className="help">
        A list of the files in a folder, so that “Find files by name” answers at once. It has names, sizes and times, never what is in the files, and knows nothing of later changes until you update it.
      </p>
      <div className="params">
        <label className="field" htmlFor="ix-folder">
          <span>Folder</span>
          <input id="ix-folder" type="text" className="mono" spellCheck={false} autoCapitalize="off" autoComplete="off" value={folder} onChange={(e) => set("folder", e.target.value)} />
          <small className="muted">With everything in it. A whole disk can take several minutes.</small>
        </label>
        <label className="field" htmlFor="ix-name">
          <span>Name</span>
          <input
            id="ix-name"
            type="text"
            spellCheck={false}
            autoComplete="off"
            value={name}
            onChange={(e) => {
              // emptied: named after the folder again
              const { name: _, ...rest } = p.values;
              p.onValues(e.target.value === "" ? rest : { ...rest, name: e.target.value });
            }}
          />
          <small className="muted">{clean === null ? "Letters, digits, spaces, “.”, “-” and “_”." : "Offered from the folder; change it if you like."}</small>
        </label>
        <label className="field" htmlFor="ix-about">
          <span>Description</span>
          <input id="ix-about" type="text" maxLength={300} value={description} onChange={(e) => set("description", e.target.value)} />
          <small className="muted">If you like.</small>
        </label>
      </div>
      <div className="actions">
        {p.running ? (
          <button key="cancel" type="button" className="danger" onClick={p.onCancel}>
            <Stop size={14} /> Cancel
          </button>
        ) : (
          <button key="run" type="submit" className="primary" disabled={!ok}>
            <Play size={14} /> {old ? "Update the index" : "Make the index"}
          </button>
        )}
        {old && (
          <span className="muted small">
            Takes the place of {old.name}, made of {old.folder} {humanTime(old.created)}.
          </span>
        )}
        {error && <span className="error small">{error}</span>}
      </div>
      {q.isError && <p className="error">{(q.error as Error).message}</p>}
      {all.length > 0 && (
        <div className="snap-list">
          <table className="grid">
            <thead>
              <tr>
                <th>Name</th>
                <th>Description</th>
                <th>Folder</th>
                <th>Made</th>
                <th>Entries</th>
                <th>Size</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {all.map((i) => (
                <tr key={i.name}>
                  <td>{i.name}</td>
                  <td>{i.description}</td>
                  <td>
                    <code>{i.folder}</code>
                  </td>
                  <td>{humanTime(i.created)}</td>
                  <td>{count(i.rows)}</td>
                  <td>{humanBytes(i.bytes)}</td>
                  <td className="row-actions">
                    {i.own ? (
                      <>
                        <button
                          type="button"
                          className="link-btn small"
                          disabled={p.running || !i.folder}
                          title="Read the folder again"
                          onClick={() => {
                            const v = { folder: i.folder, name: i.name, description: i.description };
                            p.onValues(v);
                            make(v, true);
                          }}
                        >
                          Update
                        </button>
                        <button type="button" className="icon-btn" aria-label={`Delete ${i.name}`} title="Delete" disabled={p.running} onClick={() => del(i)}>
                          <Trash size={13} />
                        </button>
                      </>
                    ) : (
                      <span className="muted small">made by updatedb</span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </form>
  );
}
