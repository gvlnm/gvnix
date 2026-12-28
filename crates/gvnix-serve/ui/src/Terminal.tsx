// "Open a terminal" (owner 2026-12-28): the programs that this computer has, and what runs in the
// window. The server knows how each is started; the page only names it.

import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get } from "./api";

/** its key in the tree */
export const TERMINAL = "page:terminal";

interface Choice {
  terminal: string;
  shell: string;
  dir: string;
}
interface Found {
  /** `gvnix`: it takes a command, such as `gvnix sh` */
  terminals: { name: string; gvnix: boolean }[];
  shells: { id: string; name: string }[];
  last: Choice | null;
}

export function Terminal({ onSettings }: { onSettings: () => void }) {
  const q = useQuery({ queryKey: ["terminals"], queryFn: () => get<Found>("/api/terminals"), staleTime: 0, refetchOnMount: "always" });
  if (q.isPending) return <p className="muted">Loading…</p>;
  return (
    <div className="item-form">
      <h1 className="title">Open a terminal</h1>
      {q.isError ? (
        <p className="error">
          {(q.error as Error).message}{" "}
          <button type="button" className="link-btn" onClick={onSettings}>
            Settings
          </button>
        </p>
      ) : q.data.terminals.length === 0 ? (
        <p className="help">No terminal program was found on this computer, or it has no desktop now.</p>
      ) : (
        <TerminalForm found={q.data} />
      )}
    </div>
  );
}

function TerminalForm({ found }: { found: Found }) {
  const qc = useQueryClient();
  const last = found.last;
  const known = found.terminals.some((t) => t.name === last?.terminal);
  const [terminal, setTerminal] = useState(known ? last!.terminal : found.terminals[0].name);
  const [shell, setShell] = useState(found.shells.some((s) => s.id === last?.shell) ? last!.shell : found.shells[0].id);
  const [dir, setDir] = useState(last?.dir || "~");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ text: string; bad?: boolean } | null>(null);
  const t = found.terminals.find((x) => x.name === terminal);
  // one that takes no command opens with the user's own shell
  const shells = found.shells.filter((s) => s.id !== "gvnix" || t?.gvnix);
  const chosen = shells.some((s) => s.id === shell) ? shell : shells[0].id;
  const open = async () => {
    setBusy(true);
    setSaid(null);
    try {
      await api("POST", "/api/terminals", { terminal, shell: chosen, dir });
      setSaid({ text: "Opened. The window may be behind this one." });
      await qc.invalidateQueries({ queryKey: ["tree"] });
    } catch (x) {
      setSaid({ text: (x as Error).message, bad: true });
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (!busy) void open();
      }}
    >
      <p className="help">A window of its own on this computer. It stays when this page or gvnix ends.</p>
      <div className="params">
        <label className="field" htmlFor="term-program">
          <span>Terminal</span>
          <select id="term-program" value={terminal} onChange={(e) => setTerminal(e.target.value)}>
            {found.terminals.map((x) => (
              <option key={x.name}>{x.name}</option>
            ))}
          </select>
        </label>
        <label className="field" htmlFor="term-shell">
          <span>Shell</span>
          <select id="term-shell" value={chosen} onChange={(e) => setShell(e.target.value)}>
            {shells.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field" htmlFor="term-dir">
          <span>Folder</span>
          <input id="term-dir" type="text" className="mono" value={dir} onChange={(e) => setDir(e.target.value)} />
        </label>
      </div>
      <p className="muted small">
        {chosen === "gvnix" ? "gvnix sh has all of gvnix's commands. There they can also change and delete files, unlike on this page." : t && !t.gvnix ? `${t.name} opens only with your usual shell.` : "Your computer's own commands and rights, as in any terminal."}
      </p>
      <div className="actions">
        <button type="submit" className="primary" disabled={busy}>
          Open
        </button>
        {said && <span className={said.bad ? "error" : "ok"} role="status">{said.text}</span>}
      </div>
    </form>
  );
}
