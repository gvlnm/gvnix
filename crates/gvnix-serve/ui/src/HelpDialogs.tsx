// The Examples… and the fields (schema) dialogs, one tab per applet the snippet names.

import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { describeUrl, examplesUrl, get, type Describe, type Examples } from "./api";
import { filterExamples, parseExamples } from "./format";
import { Dialog } from "./Dialog";
import { Search } from "./icons";

function AppletTabs({ applets, current, onPick }: { applets: string[]; current: string; onPick: (a: string) => void }) {
  if (applets.length < 2) return null;
  return (
    <div className="dlg-tabs" role="tablist">
      {applets.map((a) => (
        <button key={a} type="button" role="tab" aria-selected={a === current} className={a === current ? "on" : ""} onClick={() => onPick(a)}>
          {a}
        </button>
      ))}
    </div>
  );
}

export function ExamplesDialog({ applets, onUse, onClose }: { applets: string[]; onUse: (command: string) => void; onClose: () => void }) {
  const [applet, setApplet] = useState(applets[0]);
  const [q, setQ] = useState("");
  const ex = useQuery({ queryKey: ["examples", applet], queryFn: () => get<Examples>(examplesUrl(applet)), staleTime: Infinity });
  const lines = useMemo(() => filterExamples(parseExamples(ex.data?.text ?? ""), q), [ex.data, q]);
  return (
    <Dialog title={`Examples: ${applets.join(", ")}`} onClose={onClose} wide>
      <AppletTabs applets={applets} current={applet} onPick={setApplet} />
      <label className="search">
        <Search size={14} />
        <input type="search" placeholder="Search the examples" value={q} onChange={(e) => setQ(e.target.value)} />
      </label>
      <p className="muted small">“Use” copies an example into the command box, where you can change it before you run it.</p>
      <div className="examples">
        {ex.isPending && <p className="muted">Loading…</p>}
        {ex.isError && <p className="error">{(ex.error as Error).message}</p>}
        {ex.data && lines.length === 0 && <p className="muted">{q.trim() ? `No example mentions “${q.trim()}”.` : "This command has no examples."}</p>}
        {lines.map((l, i) =>
          l.kind === "heading" ? (
            <div key={i} className="ex-head">
              {l.text}
            </div>
          ) : l.kind === "example" ? (
            <div key={i} className="ex-line">
              <button type="button" className="secondary small" onClick={() => onUse(l.command)} title={`Put “${l.command}” into the command box`}>
                Use
              </button>
              <code className="ex-cmd">gvnix {l.command}</code>
              {l.comment && <span className="ex-comment"># {l.comment}</span>}
            </div>
          ) : (
            <div key={i} className="ex-text">
              {l.text || " "}
            </div>
          ),
        )}
      </div>
    </Dialog>
  );
}

export function SchemaDialog({ applets, first, onClose }: { applets: string[]; first: string; onClose: () => void }) {
  const [applet, setApplet] = useState(first);
  const d = useQuery({ queryKey: ["describe", applet], queryFn: () => get<Describe>(describeUrl(applet)), staleTime: Infinity });
  const fields = d.data?.schema?.fields ?? [];
  return (
    <Dialog title={`Fields of ${applet}`} onClose={onClose} wide>
      <AppletTabs applets={applets} current={applet} onPick={setApplet} />
      <p className="muted small">
        Each row of {applet}'s table has these fields. Use their names in <code>--select</code> and in <code>--sql</code> conditions.
      </p>
      {d.isPending && <p className="muted">Loading…</p>}
      {d.isError && <p className="error">{(d.error as Error).message}</p>}
      {d.data && fields.length === 0 && <p className="muted">{applet} prints text, not rows: it has no fields.</p>}
      {fields.length > 0 && (
        <div className="schema-wrap">
          <table className="grid schema">
            <thead>
              <tr>
                <th>Name</th>
                <th>Type</th>
                <th>What it is</th>
              </tr>
            </thead>
            <tbody>
              {fields.map((f) => (
                <tr key={f.name}>
                  <td className="mono">{f.name}</td>
                  <td className="mono">{f.type}</td>
                  <td>{f.doc}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Dialog>
  );
}
