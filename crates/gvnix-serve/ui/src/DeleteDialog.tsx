// The window before files are deleted (owner 2026-12-28): what goes, what stays and why; the Trash
// unless the person chooses otherwise.

import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import { count, humanBytes } from "./format";
import { split, type Check, type Deleted } from "./deleting";
import { Dialog } from "./Dialog";

const files = (n: number) => `${count(n)} ${n === 1 ? "file" : "files"}`;

export function DeleteDialog(p: { run: string; paths: string[]; onClose: () => void; onDone: (files: Deleted[], forGood: boolean) => void }) {
  const [check, setCheck] = useState<Check | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [forGood, setForGood] = useState(false);
  const [busy, setBusy] = useState(false);
  const asked = useRef(false);
  useEffect(() => {
    // once: each answer has its own ticket
    if (asked.current) return;
    asked.current = true;
    api<Check>("POST", "/api/delete/check", { run: p.run, paths: p.paths }).then(setCheck, (e: Error) => setError(e.message));
  }, []);
  const go = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api<{ files: Deleted[] }>("POST", "/api/delete", { ticket: check!.ticket, how: forGood ? "permanent" : "trash" });
      p.onDone(r.files, forGood);
    } catch (e) {
      // the ticket may be used up: what happened is not known here
      setBusy(false);
      setCheck(null);
      setError(`${(e as Error).message} Close this and run the command again to see what is there.`);
    }
  };
  const bin = check?.trash ?? "Trash";
  const s = check && split(check, forGood);
  return (
    <Dialog
      wide
      title="Delete files"
      onClose={() => !busy && p.onClose()}
      footer={
        <>
          <button type="button" className={forGood ? "danger" : "primary"} disabled={busy || !s || s.go.length === 0} onClick={go}>
            {busy ? "Working…" : forGood ? `Delete ${files(s?.go.length ?? 0)} permanently` : `Move ${files(s?.go.length ?? 0)} to the ${bin}`}
          </button>
          <button type="button" className="secondary" disabled={busy} onClick={p.onClose}>
            Cancel
          </button>
        </>
      }
    >
      {error && <p className="error">{error}</p>}
      {!check && !error && <p className="muted">Looking at the files…</p>}
      {s && (
        <>
          <fieldset className="how" disabled={busy}>
            <label>
              <input type="radio" name="how" checked={!forGood} onChange={() => setForGood(false)} />
              <span>
                <b>Move to the {bin}</b>
                <small className="muted">You can still take them back. The space is free once you empty the {bin}.</small>
              </span>
            </label>
            <label>
              <input type="radio" name="how" checked={forGood} onChange={() => setForGood(true)} />
              <span>
                <b>Delete permanently</b>
                <small className="muted">The space is free at once. This cannot be undone.</small>
              </span>
            </label>
          </fieldset>
          <p>
            <b>{s.go.length === 0 ? "None of these files can be deleted this way." : `${files(s.go.length)}, ${humanBytes(s.bytes)}`}</b>
          </p>
          {s.go.length > 0 && (
            <ul className="del-list">
              {s.go.map((f) => (
                <li key={f.path}>
                  <span className="mono">{f.real}</span> <span className="nowrap">{humanBytes(f.size ?? 0)}</span>
                  {f.warnings?.map((w) => (
                    <div key={w} className="warn-line">
                      Careful: {w}.
                    </div>
                  ))}
                </li>
              ))}
            </ul>
          )}
          {s.stay.length > 0 && (
            <>
              <p>
                <b>{s.stay.length === 1 ? "This one stays" : `These ${count(s.stay.length)} stay`}</b>
              </p>
              <ul className="del-list">
                {s.stay.map((f) => (
                  <li key={f.path}>
                    <span className="mono">{f.path}</span>
                    <div className="warn-line">{f.why}</div>
                  </li>
                ))}
              </ul>
            </>
          )}
        </>
      )}
    </Dialog>
  );
}

/** What became of the files deleted from this result. */
export function DeletedNotice({ deleted }: { deleted?: Record<string, Deleted & { forGood: boolean }> }) {
  const all = Object.values(deleted ?? {});
  if (all.length === 0) return null;
  const done = (forGood: boolean) => all.filter((d) => d.error === null && d.forGood === forGood);
  const bytes = (l: Deleted[]) => humanBytes(l.reduce((n, d) => n + d.size, 0));
  const [trashed, erased, failed] = [done(false), done(true), all.filter((d) => d.error !== null)];
  return (
    <div className="notices" role="status">
      {trashed.length > 0 && (
        <div className="notice good">
          Moved to the Trash or Recycle Bin: {files(trashed.length)}, {bytes(trashed)}. The space is free once you empty it.
        </div>
      )}
      {erased.length > 0 && (
        <div className="notice good">
          Deleted permanently: {files(erased.length)}, {bytes(erased)}.
        </div>
      )}
      {failed.length > 0 && (
        <div className="notice bad">
          Not deleted: {files(failed.length)}.
          <ul className="del-list">
            {failed.map((d) => (
              <li key={d.path}>
                <span className="mono">{d.path}</span>: {d.error}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
