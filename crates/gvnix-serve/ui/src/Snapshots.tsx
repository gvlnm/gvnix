// Snapshots (owner 2026-12-28): save what a command shows under a name, pick one from a list,
// and see what changed since.

import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get, type RunBody } from "./api";
import { count, humanBytes, humanTime } from "./format";
import { fileName, newestSame, snapshotName, type Snapshot } from "./snapshotNames";
import { Dialog } from "./Dialog";
import { Camera, Pencil, Play, Stop, Trash } from "./icons";

export interface Choice {
  can: boolean;
  applet?: string;
  snapshots: Snapshot[];
}
const NONE: Choice = { can: false, snapshots: [] };

/** Whether the rows of this command can be kept, and what was kept before (asked again a
 *  moment after the form changes). */
export function useSnapshots(body: RunBody | null): Choice {
  const text = body ? JSON.stringify(body) : "";
  const [asked, setAsked] = useState(text);
  useEffect(() => {
    const t = setTimeout(() => setAsked(text), 300);
    return () => clearTimeout(t);
  }, [text]);
  const q = useQuery({
    queryKey: ["snapshots", "for", asked],
    queryFn: () => api<Choice>("POST", "/api/snapshots", JSON.parse(asked)),
    enabled: asked !== "",
    retry: false,
    placeholderData: (old) => old,
  });
  return asked === "" || q.isError ? NONE : (q.data ?? NONE);
}

const line = (s: Snapshot) => `${s.label} — ${humanTime(s.created)}, ${count(s.rows)} rows`;

/** The combobox: the snapshots of this very command first, then the applet's others. */
export function SnapshotSelect(p: { id?: string; value: string; from: Choice; onChange: (name: string) => void; empty?: string; label?: string }) {
  const same = p.from.snapshots.filter((s) => s.same);
  const other = p.from.snapshots.filter((s) => !s.same);
  const known = p.from.snapshots.some((s) => s.name === p.value);
  return (
    <select id={p.id} value={p.value} aria-label={p.label} onChange={(e) => p.onChange(e.target.value)}>
      <option value="">{p.from.snapshots.length === 0 ? "(none saved yet)" : (p.empty ?? "(choose)")}</option>
      {p.value !== "" && !known && <option value={p.value}>{p.value}</option>}
      {same.length > 0 && (
        <optgroup label="Of this command">
          {same.map((s) => (
            <option key={s.id} value={s.name}>
              {line(s)}
            </option>
          ))}
        </optgroup>
      )}
      {other.length > 0 && (
        <optgroup label="Of another folder or with other options">
          {other.map((s) => (
            <option key={s.id} value={s.name}>
              {line(s)} — {s.command}
            </option>
          ))}
        </optgroup>
      )}
    </select>
  );
}

export { newestSame };

/** "Save snapshot…" and, when the command does not compare already, "Compare with". */
export function SnapshotActions(p: { from: Choice; disabled: boolean; compares: boolean; onSave: (name: string, replace: boolean) => void; onCompare: (name: string) => void }) {
  const [asking, setAsking] = useState(false);
  if (!p.from.can) return null;
  return (
    <>
      <button type="button" className="secondary" disabled={p.disabled} onClick={() => setAsking(true)} title="Keep what this command finds now, to see later what changed">
        <Camera size={14} /> Save snapshot…
      </button>
      {!p.compares && p.from.snapshots.length > 0 && (
        <span className="compare" title="Run it again and show only what changed since then">
          <SnapshotSelect value="" from={p.from} label="Compare with a snapshot" empty="Compare with…" onChange={(n) => n && !p.disabled && p.onCompare(n)} />
        </span>
      )}
      {asking && (
        <NameDialog
          title="Save a snapshot"
          initial={snapshotName(new Date())}
          taken={p.from.snapshots.filter((s) => s.own).map((s) => s.label)}
          help="It keeps names, sizes and times, never the contents of files. Later, choose it to see what changed."
          onCancel={() => setAsking(false)}
          onName={(n, replace) => {
            setAsking(false);
            p.onSave(n, replace);
          }}
        />
      )}
    </>
  );
}

/** Asks for a snapshot's name; one that exists is replaced only when that is said. */
function NameDialog(p: { title: string; initial: string; taken: string[]; help: string; noReplace?: boolean; onName: (n: string, replace: boolean) => void; onCancel: () => void }) {
  const [name, setName] = useState(p.initial);
  const n = fileName(name);
  const exists = n !== null && p.taken.includes(n);
  const ok = n !== null && !(exists && p.noReplace);
  return (
    <Dialog
      title={p.title}
      onClose={p.onCancel}
      footer={
        <>
          <button type="button" className={exists ? "danger" : "primary"} disabled={!ok} onClick={() => p.onName(n!, exists)}>
            {exists && !p.noReplace ? "Replace it" : "Save"}
          </button>
          <button type="button" className="secondary" onClick={p.onCancel}>
            Cancel
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          e.stopPropagation();
          if (ok && !exists) p.onName(n!, false);
        }}
      >
        <label className="field wide">
          <span>Name</span>
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
          <small className="muted">{p.help}</small>
        </label>
        {n === null && name.trim() !== "" && <p className="error small">Use letters, digits, spaces, “.”, “-” and “_”.</p>}
        {exists && <p className="error small">You already have a snapshot named {n}.</p>}
      </form>
    </Dialog>
  );
}

const WHAT: Record<string, string> = { du: "folder sizes", find: "files", df: "disks", ps: "programs", ss: "connections", ls: "folders", locate: "file index, by week" };

/** The page of all snapshots: compare two, look at one, rename, delete. */
export function SnapshotsForm(p: { running: boolean; onRun: (b: RunBody) => void; onCancel: () => void }) {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["snapshots", "all"], queryFn: () => get<{ snapshots: Snapshot[] }>("/api/snapshots") });
  const all = q.data?.snapshots ?? [];
  const applets = [...new Set(all.map((s) => s.applet))].sort();
  const [chosen, setApplet] = useState("");
  const applet = applets.includes(chosen) ? chosen : (applets[0] ?? "");
  const list = all.filter((s) => s.applet === applet);
  const [older, setOlder] = useState("");
  const [newer, setNewer] = useState("");
  // the two newest to begin with
  const b = list.some((s) => s.id === newer) ? newer : (list[0]?.id ?? "");
  const a = list.some((s) => s.id === older) ? older : (list.find((s) => s.id !== b)?.id ?? "");
  const [renaming, setRenaming] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const act = async (f: () => Promise<unknown>) => {
    setError(null);
    try {
      await f();
    } catch (x) {
      setError((x as Error).message);
    }
    await qc.invalidateQueries({ queryKey: ["snapshots"] });
  };
  const pick = (id: string, value: string, set: (v: string) => void, label: string) => (
    <label className="field" htmlFor={id}>
      <span>{label}</span>
      <select id={id} value={value} onChange={(e) => set(e.target.value)}>
        {list.map((s) => (
          <option key={s.id} value={s.id}>
            {line(s)}
          </option>
        ))}
      </select>
    </label>
  );
  return (
    <form
      className="item-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (a && b && a !== b && !p.running) p.onRun({ stored: b, older: a });
      }}
    >
      <h1 className="title">Snapshots</h1>
      <p className="help">What commands found at one moment, kept under a name. Compare two of them, or open an item and choose “Compare with…” to compare one with now.</p>
      {q.isPending ? (
        <p className="muted">Loading…</p>
      ) : q.isError ? (
        <p className="error">{(q.error as Error).message}</p>
      ) : all.length === 0 ? (
        <p>No snapshots yet. Open an item about folders, files, disks, programs or connections and press “Save snapshot…”.</p>
      ) : (
        <>
          <div className="params">
            <label className="field" htmlFor="snap-applet">
              <span>Snapshots of</span>
              <select id="snap-applet" value={applet} onChange={(e) => setApplet(e.target.value)}>
                {applets.map((x) => (
                  <option key={x} value={x}>
                    {WHAT[x] ? `${WHAT[x]} (${x})` : x}
                  </option>
                ))}
              </select>
            </label>
            {pick("snap-old", a, setOlder, "From")}
            {pick("snap-new", b, setNewer, "To")}
          </div>
          <div className="actions">
            {p.running ? (
              <button key="cancel" type="button" className="danger" onClick={p.onCancel}>
                <Stop size={14} /> Cancel
              </button>
            ) : (
              <button key="run" type="submit" className="primary" disabled={!a || !b || a === b}>
                <Play size={14} /> Show what changed
              </button>
            )}
            {list.length < 2 && <span className="muted small">Two snapshots are needed to compare.</span>}
            {error && <span className="error small">{error}</span>}
          </div>
          <div className="snap-list">
            <table className="grid">
              <thead>
                <tr>
                  <th>Name</th>
                  <th>Saved</th>
                  <th>Rows</th>
                  <th>Size</th>
                  <th>Command</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {list.map((s) => (
                  <tr key={s.id}>
                    <td>
                      <button type="button" className="link-btn" disabled={p.running} onClick={() => p.onRun({ stored: s.id })} title="Show its rows">
                        {s.label}
                      </button>
                    </td>
                    <td>{humanTime(s.created)}</td>
                    <td>{count(s.rows)}</td>
                    <td>{humanBytes(s.bytes)}</td>
                    <td>
                      <code>{s.command}</code>
                    </td>
                    <td className="row-actions">
                      {s.own ? (
                        <>
                          <button type="button" className="icon-btn" aria-label={`Rename ${s.label}`} title="Rename" onClick={() => setRenaming(s)}>
                            <Pencil size={13} />
                          </button>
                          <button
                            type="button"
                            className="icon-btn"
                            aria-label={`Delete ${s.label}`}
                            title="Delete"
                            onClick={() =>
                              window.confirm(`Delete the snapshot “${s.label}”? This cannot be undone.`) && act(() => api("DELETE", `/api/snapshots?id=${encodeURIComponent(s.id)}`))
                            }
                          >
                            <Trash size={13} />
                          </button>
                        </>
                      ) : (
                        <span className="muted small">{s.applet === "locate" ? "made by updatedb" : "the system's"}</span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      {renaming && (
        <NameDialog
          title={`Rename ${renaming.label}`}
          initial={renaming.label}
          taken={list.filter((s) => s.own && s.id !== renaming.id).map((s) => s.label)}
          noReplace
          help="Only the name changes."
          onCancel={() => setRenaming(null)}
          onName={(name) => {
            const s = renaming;
            setRenaming(null);
            if (name !== s.label) act(() => api("POST", "/api/snapshots/rename", { id: s.id, name }));
          }}
        />
      )}
    </form>
  );
}
