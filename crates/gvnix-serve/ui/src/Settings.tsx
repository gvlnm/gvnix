// The settings (owner 2026-12-28): a tree that can be searched, one setting on each line, and
// what gvnix keeps on this computer. A change counts at once.

import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get, session } from "./api";
import { count, humanBytes, humanTime } from "./format";
import { found, shown, typed, type Branch, type Setting } from "./settingsTree";
import { showTheme, type Theme } from "./theme";
import { Search } from "./icons";

interface SettingsPage {
  branches: Branch[];
  settings: Setting[];
  server: { address: string; port: number; movable: boolean; https: boolean; https_open: boolean; fingerprint: string | null; started: number; pid: number; icon: boolean; version: string };
  /** folder, and why it is protected */
  protected: [string, string][];
  may_delete: boolean;
}
interface Sum {
  files: number;
  bytes: number;
}
export interface Stored {
  snapshots: Sum;
  indexes: Sum;
  unfinished: Sum;
  page: number;
  folder: string | null;
}

export const useStored = () => useQuery({ queryKey: ["stored"], queryFn: () => get<Stored>("/api/stored"), staleTime: 0, refetchOnMount: "always" });

/** On the pages of snapshots and indexes: what all of them take, and a word when it is much. */
export function StoredLine({ onSettings }: { onSettings: () => void }) {
  const s = useStored().data;
  if (!s) return null;
  const all = s.snapshots.bytes + s.indexes.bytes + s.unfinished.bytes;
  if (all === 0) return null;
  const much = all >= 1e9 || s.unfinished.files > 0;
  return (
    <p className={"small" + (much ? " stored-much" : " muted")}>
      Snapshots and indexes take {humanBytes(all)}
      {s.unfinished.files > 0 && ` (${humanBytes(s.unfinished.bytes)} of it is left from ones that were never finished)`}.{" "}
      {much && (
        <button type="button" className="link-btn" onClick={onSettings}>
          Tidy up…
        </button>
      )}
    </p>
  );
}

const STORED: Branch = { id: "stored", title: "Stored here" };
const STORED_WORDS = "disk space size snapshots indexes logs questions history clear delete tidy clean up unfinished database";

export function Settings(p: { onSnapshots: () => void; onIndexes: () => void; onActivity: () => void }) {
  const q = useQuery({ queryKey: ["settings"], queryFn: () => get<SettingsPage>("/api/settings"), staleTime: 0, refetchOnMount: "always" });
  const [search, setSearch] = useState("");
  const [onlyChanged, setOnlyChanged] = useState(false);
  const d = q.data;
  const tree = d ? found(d.branches, d.settings, search.trim(), onlyChanged) : [];
  const stored = !onlyChanged && (STORED_WORDS + " stored here").includes(search.trim().toLowerCase());
  const branches = [...tree.map((b) => b.branch), ...(stored ? [STORED] : [])];
  const go = (id: string) => document.getElementById(`set-${id}`)?.scrollIntoView({ block: "start", behavior: "smooth" });
  return (
    <div className="item-form settings">
      <h1 className="title">Settings</h1>
      <div className="set-top">
        <label className="search">
          <Search size={14} />
          <input type="search" autoFocus placeholder="Search the settings" value={search} onChange={(e) => setSearch(e.target.value)} aria-label="Search the settings" />
        </label>
        <label className="small">
          <input type="checkbox" checked={onlyChanged} onChange={(e) => setOnlyChanged(e.target.checked)} /> Only changed
        </label>
      </div>
      {q.isPending && <p className="muted">Loading…</p>}
      {q.isError && <p className="error">{(q.error as Error).message}</p>}
      {d && (
        <div className="set-cols">
          <nav aria-label="Groups of settings">
            {branches.map((b) => (
              <button key={b.id} type="button" className="item" onClick={() => go(b.id)}>
                {b.title}
                {d.settings.some((s) => s.branch === b.id && s.changed) && (
                  <span className="changed-dot" title="Changed">
                    {" "}
                    •
                  </span>
                )}
              </button>
            ))}
          </nav>
          <div className="set-list">
            {branches.length === 0 && <p className="muted">{onlyChanged && search.trim() === "" ? "Nothing was changed." : `No setting matches “${search.trim()}”.`}</p>}
            {tree.map((b) => (
              <section key={b.branch.id} id={`set-${b.branch.id}`}>
                <h2>{b.branch.title}</h2>
                {b.settings.map((s) => (
                  <Row key={`${s.key} ${JSON.stringify(s.value)}`} s={s} page={d} />
                ))}
              </section>
            ))}
            {stored && (
              <section id="set-stored">
                <h2>{STORED.title}</h2>
                <StoredHere {...p} />
              </section>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function Row({ s, page }: { s: Setting; page: SettingsPage }) {
  const qc = useQueryClient();
  const [text, setText] = useState(shown(s.kind, s.value));
  const [state, setState] = useState<{ busy?: boolean; error?: string; note?: string }>({});
  // HTTPS is turned on: the certificate's fingerprint, to compare with the browser's warning
  const [finger, setFinger] = useState<string | null>(null);
  const id = `set-${s.key}`;
  const secure = async () => {
    setState({ busy: true });
    try {
      setFinger((await api<{ fingerprint: string }>("POST", "/api/certificate", {})).fingerprint);
      setState({});
    } catch (x) {
      setState({ error: (x as Error).message });
    }
  };
  const save = async (value: unknown) => {
    setState({ busy: true });
    try {
      const r = await api<{ goto?: string; later?: boolean }>("POST", "/api/settings", { key: s.key, value });
      if (r.goto) {
        // the same page at its new address; the key goes along
        location.replace(`${r.goto}#token=${session.get() ?? ""}&settings`);
        return;
      }
      if (s.key === "page.theme") showTheme((value ?? s.default) as Theme);
      setState({ note: !r.later ? "Saved." : s.key === "server.https" ? "Saved. An option or config.yml decides it for this server; a start without them uses it." : "Saved. This server was started with --address; the next start uses it." });
      await Promise.all(["settings", "whoami"].map((k) => qc.invalidateQueries({ queryKey: [k] })));
    } catch (x) {
      setState({ error: (x as Error).message });
    }
  };
  const value = typed(s.kind, text);
  const dirty = text.trim() !== shown(s.kind, s.value);
  let input;
  if (s.kind.type === "bool")
    input = (
      <label className="switch">
        <input id={id} type="checkbox" checked={s.value === true || finger !== null} disabled={state.busy || finger !== null} onChange={(e) => (s.key === "server.https" && e.target.checked && page.server.https_open ? secure() : save(e.target.checked))} /> {s.value === true ? "Yes" : "No"}
      </label>
    );
  else if (s.kind.type === "choice")
    input = (
      <select id={id} value={String(s.value)} disabled={state.busy} onChange={(e) => save(e.target.value)}>
        {s.kind.choices.map(([v, label]) => (
          <option key={v} value={v}>
            {label}
          </option>
        ))}
      </select>
    );
  else
    input = (
      <>
        {s.kind.type === "folders" ? (
          <textarea id={id} className="mono" rows={3} spellCheck={false} value={text} placeholder="~/Documents" onChange={(e) => setText(e.target.value)} />
        ) : (
          <input id={id} type="number" min={s.kind.min} max={s.kind.max} value={text} onChange={(e) => setText(e.target.value)} />
        )}
        {s.kind.type === "int" && s.kind.unit && <span className="muted">{s.kind.unit}</span>}
        {dirty && (
          <button type="submit" className="primary small" disabled={state.busy || value === null}>
            {s.key === "server.port" && page.server.movable ? "Change" : "Save"}
          </button>
        )}
      </>
    );
  return (
    <form
      className="set-row"
      onSubmit={(e) => {
        e.preventDefault();
        if (value !== null && dirty) save(value);
      }}
    >
      <label className="set-name" htmlFor={id}>
        {s.title}
        {s.changed && (
          <span className="changed-dot" title="Changed">
            {" "}
            •
          </span>
        )}
      </label>
      <div className="set-value">
        {input}
        {s.changed && !dirty && (
          <button type="button" className="link-btn small" disabled={state.busy} onClick={() => save(null)}>
            Back to {s.kind.type === "folders" ? "none" : s.kind.type === "choice" ? (s.kind.choices.find((c) => c[0] === s.default)?.[1] ?? "") : s.kind.type === "bool" ? (s.default ? "yes" : "no") : String(s.default)}
          </button>
        )}
      </div>
      {finger && (
        <div className="set-https" role="group" aria-label="Before you change to HTTPS">
          <p>
            <b>Your browser will warn next.</b> It says that the connection is not private, because gvnix made its certificate itself. To be sure
            that it is this one, open the certificate from the warning and compare its SHA-256 fingerprint:
          </p>
          <p>
            <code>{finger}</code>
          </p>
          <p className="muted small">Copy it first: this page moves to the new address. Then choose “Advanced” and go on. Some browsers ask again after some days, and all do after a year, when gvnix makes a new certificate.</p>
          <div className="set-value">
            <button type="button" className="primary small" disabled={state.busy} onClick={() => save(true)}>
              Change to HTTPS
            </button>
            <button type="button" className="link-btn small" onClick={() => setFinger(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {state.error && <p className="error small">Not changed: {state.error}</p>}
      {state.note && <p className="ok small">{state.note}</p>}
      {dirty && value === null && s.kind.type === "int" && (
        <p className="error small">
          A whole number from {s.kind.min} to {s.kind.max}.
        </p>
      )}
      <p className="muted small">
        {s.doc} <code>{s.key}</code>
      </p>
      {s.key === "server.port" && (
        <p className="muted small">
          Now at <code>{page.server.address}</code>, since {humanTime(page.server.started * 1e9)}; process {page.server.pid}, started {page.server.icon ? "by the icon" : "in a terminal"}.
        </p>
      )}
      {s.key === "server.https" && <WhyHttp server={page.server} />}
      {s.key === "delete.allow" && !page.may_delete && <p className="muted small">It does not count now: files are deleted only from the page on this computer, without administrator rights.</p>}
      {s.key === "delete.protected" && <AlwaysProtected list={page.protected} />}
    </form>
  );
}

/** After the settings were opened: goes to HTTPS there, with its explanation open. */
export function showWhyHttp(tries = 40) {
  const row = document.getElementById("set-server.https")?.closest("form");
  if (row) {
    row.querySelector("details")?.setAttribute("open", "");
    row.scrollIntoView({ block: "center" });
  } else if (tries > 0) setTimeout(() => showWhyHttp(tries - 1), 50);
}

function WhyHttp({ server }: { server: SettingsPage["server"] }) {
  return (
    <>
      {server.https && server.fingerprint && (
        <p className="muted small">
          On now. The certificate's SHA-256 fingerprint: <code>{server.fingerprint}</code>
        </p>
      )}
      <details className="small">
        <summary>{server.https ? "Would plain http be less safe here?" : "Why does the address say http, and is that safe?"}</summary>
        <ul className="problem-list">
          <li>The address 127.0.0.1 is this computer itself. What goes there never reaches your network or Wi-Fi, so nobody there can read it.</li>
          <li>On this computer, listening to it needs an administrator's rights, and whoever has those can read your files as well. HTTPS does not keep them out.</li>
          <li>The page needs a key, which is new each time gvnix starts. Other users of this computer do not have it.</li>
          <li>For other computers, gvnix uses HTTPS and a password, unless it is told not to.</li>
        </ul>
      </details>
    </>
  );
}

function AlwaysProtected({ list }: { list: [string, string][] }) {
  const others = list.filter(([, why]) => !why.startsWith("your settings"));
  return (
    <details className="small">
      <summary>{count(others.length)} more folders are always protected</summary>
      <ul className="problem-list">
        {others.map(([f, why]) => (
          <li key={f}>
            <code>{f}</code> <span className="muted">{why}</span>
          </li>
        ))}
      </ul>
    </details>
  );
}

function StoredHere(p: { onSnapshots: () => void; onIndexes: () => void; onActivity: () => void }) {
  const qc = useQueryClient();
  const q = useStored();
  const [error, setError] = useState<string | null>(null);
  if (!q.data) return <p className={q.isError ? "error" : "muted"}>{q.isError ? (q.error as Error).message : "Loading…"}</p>;
  const s = q.data;
  const tidy = async (what: string, question: string) => {
    if (!window.confirm(question)) return;
    setError(null);
    try {
      await api("DELETE", `/api/stored?what=${what}`);
    } catch (x) {
      setError((x as Error).message);
    }
    await Promise.all(["stored", "activity", "tree"].map((k) => qc.invalidateQueries({ queryKey: [k] })));
  };
  const line = (title: string, bytes: number, files: number | null, action: React.ReactNode, about: string) => (
    <tr>
      <td>
        {title}
        <div className="muted small">{about}</div>
      </td>
      <td className="num">{files === null ? "" : count(files)}</td>
      <td className="num">{humanBytes(bytes)}</td>
      <td className="row-actions">{action}</td>
    </tr>
  );
  const link = (text: string, f: () => void) => (
    <button type="button" className="link-btn small" onClick={f}>
      {text}
    </button>
  );
  return (
    <>
      {s.folder && (
        <p className="muted small">
          In <code>{s.folder}</code>.
        </p>
      )}
      <table className="grid">
        <thead>
          <tr>
            <th>What</th>
            <th className="num">Files</th>
            <th className="num">Size</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {line("Snapshots", s.snapshots.bytes, s.snapshots.files, link("Look and delete…", p.onSnapshots), "What commands found at one moment, to compare with later.")}
          {line("File indexes", s.indexes.bytes, s.indexes.files, link("Look and delete…", p.onIndexes), "Lists of files, for finding them by name at once.")}
          {s.unfinished.files > 0 &&
            line(
              "Unfinished",
              s.unfinished.bytes,
              s.unfinished.files,
              link("Delete…", () => tidy("unfinished", `Delete ${count(s.unfinished.files)} unfinished files (${humanBytes(s.unfinished.bytes)})? Nothing uses them.`)),
              "Left from snapshots and indexes whose making was stopped more than a day ago. Of no use.",
            )}
          {line(
            "Settings, own snippets, tabs, activity",
            s.page,
            null,
            <>
              {link("Look at the activity", p.onActivity)}
              {link("Clear the questions…", () => tidy("questions", "Forget which questions were asked? “Frequently used” begins anew. What was deleted stays in the log."))}
            </>,
            "The page's own database.",
          )}
        </tbody>
      </table>
      {error && <p className="error small">{error}</p>}
    </>
  );
}

/** Lines that stay at the top for as long as they are true: another program has the port, or
 *  nothing can be kept. */
export function Notices({ port, problem, onSettings }: { port?: string | null; problem?: string | null; onSettings: () => void }) {
  const [hidden, setHidden] = useState(false);
  useEffect(() => setHidden(false), [port, problem]);
  if (hidden || (!port && !problem)) return null;
  return (
    <div className="notices" role="status">
      <div>
        {port && (
          <p>
            {port}{" "}
            <button type="button" className="link-btn" onClick={onSettings}>
              Choose another port
            </button>
          </p>
        )}
        {problem && <p>{problem}</p>}
      </div>
      <button type="button" className="link-btn small" onClick={() => setHidden(true)}>
        Hide
      </button>
    </div>
  );
}
