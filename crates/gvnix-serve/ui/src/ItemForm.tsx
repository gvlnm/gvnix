// R1/H1: the item's form, the command it will run, Run and Cancel; the free command box.

import { useEffect, useRef, useState, type FormEvent } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get, snippetUrl, ApiError, type Param, type RunBody, type Snippet, type SnippetInfo, type SnapshotOptions } from "./api";
import { newestSame, SnapshotActions, SnapshotSelect, useSnapshots, type Choice } from "./Snapshots";
import { IndexSelect } from "./Indexes";
import { previewArgv, showCommand, splitCommand } from "./format";
import type { Tab } from "./tabs";
import { FilterBuilder } from "./Filter";
import { t } from "./i18n";
import { Book, Columns, Funnel, Pencil, Play, Save, Stop, Trash } from "./icons";
import { formValues, ownCopy, saveOwn, suggestedName } from "./snippetSave";
import { ExamplesDialog, SchemaDialog } from "./HelpDialogs";
import { SaveDialog } from "./Dialog";
import { saveAsFile, VersionsDialog } from "./Versions";

const PLACEHOLDER: Record<string, string> = { size: "for example 500M or 2G", duration: "for example 30d, 12h or 2w", path: "a folder, like ~/Documents" };

/** The filter panel of a form: whether it is open, and a Run that waits for its last change, or
 *  until the server has looked at the changed command (`blocked`). */
function useFilter(blocked: boolean, run: () => void) {
  const [open, setOpen] = useState(false);
  const [state, setState] = useState<"ready" | "pending" | "wrong">("ready");
  const [soon, setSoon] = useState(false);
  const busy = open && state !== "ready";
  useEffect(() => {
    if (!soon) return;
    if (open && state === "wrong") return setSoon(false);
    if (busy || blocked) return;
    setSoon(false);
    run();
  }, [soon, busy, blocked, state]);
  return {
    open,
    setState,
    toggle: () => {
      setState("ready");
      setOpen((o) => !o);
    },
    wrong: open && state === "wrong",
    /** true: the change is not in the command yet; it runs as soon as it is */
    wait: () => {
      if (!busy && !blocked) return false;
      setSoon(!(open && state === "wrong"));
      return true;
    },
  };
}

function FilterButton({ open, onClick, disabled }: { open: boolean; onClick: () => void; disabled?: boolean }) {
  return (
    <button type="button" className={"secondary" + (open ? " on" : "")} aria-expanded={open} onClick={onClick} disabled={disabled} title={t("filter.open.title")}>
      <Funnel size={14} /> {t("filter.open")}
    </button>
  );
}

// Run and Cancel are two elements (their keys), never one that changes type: a Cancel click
// re-renders while the browser still handles it, and a button turned into Run (submit) then
// submitted the form, starting the command again (owner 2026-12-12, real mouse clicks only).
function RunButtons({ running, onCancel, disabled }: { running: boolean; onCancel: () => void; disabled?: boolean }) {
  return running ? (
    <button
      key="cancel"
      type="button"
      className="danger"
      onClick={(e) => {
        e.preventDefault();
        onCancel();
      }}
    >
      <Stop size={14} /> Cancel
    </button>
  ) : (
    <button key="run" type="submit" className="primary" disabled={disabled}>
      <Play size={14} /> Run
    </button>
  );
}

export function SnippetForm(p: {
  tab: Tab;
  running: boolean;
  onValues: (v: Record<string, string>) => void;
  onTitle: (t: string) => void;
  onEdited: (command: string | undefined) => void;
  onRun: (values: Record<string, string>, edited?: Snippet, snap?: SnapshotOptions) => void;
  onCancel: () => void;
  onOpenKey: (key: string, title: string, category: string, values: Record<string, string>) => void;
  onDeleted: () => void;
  onIndexes: () => void;
}) {
  const qc = useQueryClient();
  const key = p.tab.key!;
  const q = useQuery({ queryKey: ["snippet", key], queryFn: () => get<SnippetInfo>(snippetUrl(key)) });
  const [note, setNote] = useState<{ text: string; bad?: boolean } | null>(null);
  const [tried, setTried] = useState(false);
  const [editing, setEditing] = useState(p.tab.edited !== undefined);
  const [dialog, setDialog] = useState<null | { kind: "examples" } | { kind: "schema"; applet: string } | { kind: "save" } | { kind: "versions" }>(null);
  const [saving, setSaving] = useState<{ busy: boolean; error: string | null }>({ busy: false, error: null });
  const edited = p.tab.edited;
  const check = useCheck(q.data?.snippet, edited);
  const typed = q.data ? formValues(q.data, p.tab.values) : null;
  const body: RunBody | null =
    !q.data || !typed || (edited !== undefined && (check.pending || !!check.error))
      ? null
      : edited === undefined
        ? { key, values: typed }
        : { snippet: { ...q.data.snippet, command: edited }, values: typed };
  const snaps = useSnapshots(body);
  const filter = useFilter(edited !== undefined && check.pending, () => runNow.current());
  const runNow = useRef(() => {});

  useEffect(() => {
    if (q.data) p.onTitle(q.data.snippet.title);
  }, [q.data?.snippet.title]);

  if (q.isPending) return <p className="muted">Loading…</p>;
  if (q.isError) {
    const gone = q.error instanceof ApiError && q.error.status === 404;
    return (
      <div>
        <h1 className="title">{p.tab.title}</h1>
        <p className="error">{gone ? "This item is no longer available (it was removed or renamed)." : (q.error as Error).message}</p>
        {gone && (
          <button onClick={p.onDeleted} className="secondary">
            Close this tab
          </button>
        )}
      </div>
    );
  }

  const info = q.data;
  const { snippet: s, group, own } = info;
  const helpFor = s.help_for?.length ? s.help_for : [info.argv[0]].filter(Boolean);
  const params = s.params ?? [];
  const all = formValues(info, p.tab.values);
  const compares = params.some((pa) => pa.type === "snapshot");
  // no snapshot chosen: the newest of this very command
  for (const pa of params) if (pa.type === "snapshot" && all[pa.name] === "") all[pa.name] = newestSame(snaps.snapshots);
  const missing = params.filter((pa) => pa.required && all[pa.name].trim() === "");
  const set = (name: string, v: string) => p.onValues({ ...p.tab.values, [name]: v });
  const words = edited === undefined ? info.argv : (check.argv ?? info.argv);
  const preview = showCommand(["gvnix", ...previewArgv(words, params, all)]);
  const invalid = edited !== undefined && (check.pending || !!check.error);

  const setCommand = (c: string) => p.onEdited(c === s.command ? undefined : c);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!filter.wait()) runNow.current();
  };
  runNow.current = () => {
    setTried(true);
    if (missing.length || p.running || invalid) return;
    setNote(null);
    p.onRun(all, edited === undefined ? undefined : { ...s, command: edited });
  };
  const snapRun = (snap: SnapshotOptions) => {
    setNote(null);
    p.onRun(all, edited === undefined ? undefined : { ...s, command: edited }, snap);
  };

  const save = async (title: string) => {
    setSaving({ busy: true, error: null });
    try {
      const copy = ownCopy(info, p.tab.values, edited, title);
      const k = await saveOwn(copy, own && copy.id === s.id);
      setSaving({ busy: false, error: null });
      if (k === null) return;
      setDialog(null);
      await qc.invalidateQueries({ queryKey: ["tree"] });
      await qc.invalidateQueries({ queryKey: ["snippet", k] });
      p.onEdited(undefined);
      if (k === key) {
        setEditing(false);
        setNote({ text: "Saved." });
      } else p.onOpenKey(k, copy.title, copy.category, {});
    } catch (x) {
      setSaving({ busy: false, error: `Could not save: ${(x as Error).message}` });
    }
  };

  const del = async () => {
    if (!window.confirm(`Delete your snippet “${s.title}”? “Activity” can bring it back.`)) return;
    try {
      await api("DELETE", `/api/snippets?key=${encodeURIComponent(key)}`);
      await qc.invalidateQueries({ queryKey: ["tree"] });
      qc.removeQueries({ queryKey: ["snippet", key] });
      p.onEdited(undefined);
      p.onDeleted();
    } catch (x) {
      setNote({ text: `Could not delete: ${(x as Error).message}`, bad: true });
    }
  };

  return (
    <form onSubmit={submit} className="item-form">
      <div className="title-row">
        <h1 className="title">{s.title}</h1>
        <span className={"badge " + group}>{group === "system" ? "built in" : own ? "yours" : group === "user" ? "from a file" : "public"}</span>
        {edited !== undefined && (
          <span className="badge changed" title="You changed the command; save it as your own snippet to keep it">
            changed
          </span>
        )}
        <span className="spacer" />
        <button type="button" className="secondary small" onClick={() => setDialog({ kind: "examples" })} title={`Examples of ${helpFor.join(", ")}`}>
          <Book size={13} /> Examples…
        </button>
      </div>
      {s.help && <p className="help">{s.help}</p>}
      {info.file && (
        <p className="muted small">
          In the file <code>{info.file}</code>. To change it, edit the file, or save your own copy.
        </p>
      )}
      {params.length > 0 ? (
        <div className="params">
          {params.map((pa) => (
            <ParamInput key={pa.name} p={pa} snaps={snaps} onIndexes={p.onIndexes} value={all[pa.name]} onChange={(v) => set(pa.name, v)} missing={tried && missing.includes(pa)} />
          ))}
        </div>
      ) : (
        <p className="muted small">Nothing to fill in: just press Run.</p>
      )}
      {editing ? (
        <div className="command-edit">
          <div className="command editing">
            <span className="command-label">Command</span>
            <input
              className="mono grow"
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              aria-label="Command (the {names} are filled from the form)"
              value={edited ?? s.command}
              onChange={(e) => setCommand(e.target.value)}
            />
            <button
              type="button"
              className="link-btn small"
              disabled={edited === undefined}
              onClick={() => {
                p.onEdited(undefined);
              }}
              title="Put the original command back"
            >
              Reset
            </button>
            <button type="button" className="link-btn small" onClick={() => setEditing(edited !== undefined)} title="Close the editor">
              Done
            </button>
          </div>
          {edited !== undefined && check.error && <p className="error small">{check.error}</p>}
          <div className="command preview" title="The command that will run">
            <span className="command-label">{check.pending && edited !== undefined ? "Checking…" : "Runs"}</span>
            <code>{preview}</code>
          </div>
          <p className="muted small">
            Words in braces, like <code>{"{path}"}</code>, are filled in from the form above.
          </p>
        </div>
      ) : (
        <div className="command" title="The command that will run (gvnix fills in the values itself)">
          <span className="command-label">Command</span>
          <code className="grow">{preview}</code>
          <button type="button" className="link-btn small edit-btn" onClick={() => setEditing(true)} title="Change the command">
            <Pencil size={13} /> Edit
          </button>
        </div>
      )}
      {filter.open && (
        <FilterBuilder
          command={edited ?? s.command}
          applet={words[0]}
          body={(command) => ({ snippet: { ...s, command, output: "rows" }, values: all })}
          form={(name) => {
            const pa = params.find((x) => x.name === name);
            return pa && { label: pa.label, value: all[name] };
          }}
          onCommand={setCommand}
          onUndo={edited === undefined ? undefined : () => p.onEdited(undefined)}
          onState={filter.setState}
          onClose={filter.toggle}
        />
      )}
      <div className="actions">
        <RunButtons running={p.running} onCancel={p.onCancel} disabled={(invalid && !check.pending) || filter.wrong} />
        <FilterButton open={filter.open} onClick={filter.toggle} />
        <button
          type="button"
          className="secondary"
          onClick={() => (own ? save(s.title) : (setSaving({ busy: false, error: null }), setDialog({ kind: "save" })))}
          title={own ? "Keep the command and the values you typed in this snippet" : "Keep a copy with your values under Snippets: User"}
        >
          <Save size={14} /> {own ? "Save changes" : "Save as my snippet"}
        </button>
        {own && (
          <>
            <button type="button" className="secondary" onClick={del}>
              <Trash size={14} /> Delete
            </button>
            <button type="button" className="link-btn" onClick={() => setDialog({ kind: "versions" })}>
              Versions…
            </button>
            <button
              type="button"
              className="link-btn"
              title="A .snippet.yml file, to give to somebody"
              onClick={() => saveAsFile(key).catch((x) => setNote({ text: (x as Error).message, bad: true }))}
            >
              Save as a file
            </button>
          </>
        )}
        <SnapshotActions
          from={snaps}
          disabled={p.running || invalid}
          compares={compares}
          onSave={(save, replace) => snapRun({ save, replace })}
          onCompare={(compare) => snapRun({ compare })}
        />
        {helpFor.map((a) => (
          <button key={a} type="button" className="secondary" onClick={() => setDialog({ kind: "schema", applet: a })} title={`The fields ${a} reports`}>
            <Columns size={14} /> {a} fields
          </button>
        ))}
        {Object.keys(p.tab.values).length > 0 && (
          <button type="button" className="link-btn" onClick={() => p.onValues({})}>
            Reset values
          </button>
        )}
        {tried && missing.length > 0 && <span className="error small">Fill in: {missing.map((m) => m.label).join(", ")}</span>}
        {note && <span className={note.bad ? "error small" : "ok small"}>{note.text}</span>}
      </div>
      {dialog?.kind === "examples" && (
        <ExamplesDialog
          applets={helpFor}
          onClose={() => setDialog(null)}
          onUse={(c) => {
            setCommand(c);
            setEditing(true);
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "schema" && <SchemaDialog applets={helpFor} first={dialog.applet} onClose={() => setDialog(null)} />}
      {dialog?.kind === "versions" && (
        <VersionsDialog
          snippet={key}
          onClose={() => setDialog(null)}
          onRestored={async () => {
            setDialog(null);
            p.onEdited(undefined);
            p.onValues({});
            await qc.invalidateQueries({ queryKey: ["snippet", key] });
            await qc.invalidateQueries({ queryKey: ["tree"] });
            setNote({ text: "The earlier version is back." });
          }}
        />
      )}
      {dialog?.kind === "save" && (
        <SaveDialog
          initialName={suggestedName(s.title)}
          busy={saving.busy}
          error={saving.error}
          onSave={save}
          onCancel={() => setDialog(null)}
        />
      )}
    </form>
  );
}

/** Checks an edited command with the server (debounced): its words, or why it is refused. */
function useCheck(s: Snippet | undefined, edited: string | undefined) {
  const [st, setSt] = useState<{ for?: string; argv?: string[]; error?: string }>({});
  useEffect(() => {
    if (!s || edited === undefined) return;
    let live = true;
    const t = setTimeout(async () => {
      try {
        const r = await api<{ argv: string[] }>("POST", "/api/check", { snippet: { ...s, command: edited } });
        if (live) setSt({ for: edited, argv: r.argv });
      } catch (x) {
        if (live) setSt({ for: edited, error: (x as Error).message });
      }
    }, 300);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [s, edited]);
  const pending = edited !== undefined && st.for !== edited;
  return { pending, argv: pending ? undefined : st.argv, error: pending ? undefined : st.error };
}

function ParamInput({ p, value, onChange, missing, snaps, onIndexes }: { p: Param; onIndexes: () => void; snaps: Choice; value: string; onChange: (v: string) => void; missing: boolean }) {
  const id = `param-${p.name}`;
  let input;
  if (p.type === "choice") {
    input = (
      <select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
        {!p.required && <option value="">(none)</option>}
        {(p.choices ?? []).map((c) => (
          <option key={c} value={c}>
            {c}
          </option>
        ))}
      </select>
    );
  } else if (p.type === "snapshot") {
    input = <SnapshotSelect id={id} value={value} from={snaps} onChange={onChange} />;
  } else if (p.type === "index") {
    input = <IndexSelect id={id} value={value} onChange={onChange} onIndexes={onIndexes} />;
  } else if (p.type === "int") {
    input = <input id={id} type="number" inputMode="numeric" step={1} min={p.min} max={p.max} value={value} onChange={(e) => onChange(e.target.value)} />;
  } else {
    input = (
      <input
        id={id}
        type="text"
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        className={p.type === "path" || p.type === "pattern" ? "mono" : ""}
        placeholder={PLACEHOLDER[p.type]}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
    );
  }
  const range = p.type === "int" && (p.min !== undefined || p.max !== undefined) ? `${p.min ?? ""} to ${p.max ?? ""}` : "";
  return (
    <label className={"field" + (missing ? " missing" : "")} htmlFor={id} title={p.help || undefined}>
      <span>
        {p.label}
        {p.required && (
          <span className="req" title="needed">
            {" "}
            *
          </span>
        )}
      </span>
      {input}
      {(p.help || range) && <small className="muted">{p.help || range}</small>}
    </label>
  );
}

export function FreeForm(p: {
  tab: Tab;
  running: boolean;
  onChange: (line: string, output: "rows" | "text") => void;
  onRun: (argv: string[], output: "rows" | "text", snap?: SnapshotOptions) => void;
  onCancel: () => void;
}) {
  const line = p.tab.line ?? "";
  const output = p.tab.output ?? "rows";
  const split = splitCommand(line);
  const [tried, setTried] = useState(false);
  const ready = !split.error && split.argv.length > 0;
  const snaps = useSnapshots(ready ? { argv: split.argv, output: "rows" } : null);
  const runNow = useRef(() => {});
  const filter = useFilter(false, () => runNow.current());
  const [before, setBefore] = useState(line);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!filter.wait()) runNow.current();
  };
  runNow.current = () => {
    setTried(true);
    if (split.error || split.argv.length === 0 || p.running) return;
    p.onRun(split.argv, output);
  };
  return (
    <form onSubmit={submit} className="item-form">
      <h1 className="title">Type a command</h1>
      <p className="help">
        One gvnix command, like <code>df -h</code>, <code>ps -e</code> or <code>ls -la ~/Documents</code>. It runs on its own (no pipes or{" "}
        <code>;</code>) and only reads: a command that would change something is refused.
      </p>
      <div className="free-row">
        <input
          className="mono grow"
          autoFocus
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          placeholder="df -h"
          value={line}
          onChange={(e) => p.onChange(e.target.value, output)}
          aria-label="Command"
        />
        <div className="seg" role="radiogroup" aria-label="Show the result as">
          {(["rows", "text"] as const).map((o) => (
            <button key={o} type="button" role="radio" aria-checked={output === o} className={output === o ? "on" : ""} onClick={() => p.onChange(line, o)}>
              {o === "rows" ? "Table" : "Text"}
            </button>
          ))}
        </div>
      </div>
      {split.argv.length > 0 && !split.error && (
        <div className="command">
          <span className="command-label">Command</span>
          <code>{showCommand(["gvnix", ...split.argv])}</code>
        </div>
      )}
      {filter.open && ready && (
        <FilterBuilder
          key={split.argv[0]}
          command={line}
          applet={split.argv[0]}
          body={(command) => {
            const w = splitCommand(command);
            return w.error || w.argv.length === 0 ? null : { argv: w.argv, output: "rows" };
          }}
          form={() => undefined}
          onCommand={(c) => p.onChange(c, "rows")}
          onUndo={line === before ? undefined : () => p.onChange(before, output)}
          onState={filter.setState}
          onClose={filter.toggle}
        />
      )}
      <div className="actions">
        <RunButtons running={p.running} onCancel={p.onCancel} disabled={filter.wrong} />
        <FilterButton
          open={filter.open && ready}
          disabled={!ready}
          onClick={() => {
            setBefore(line);
            filter.toggle();
          }}
        />
        <SnapshotActions
          from={ready ? snaps : { can: false, snapshots: [] }}
          disabled={p.running}
          compares={false}
          onSave={(save, replace) => p.onRun(split.argv, "rows", { save, replace })}
          onCompare={(compare) => p.onRun(split.argv, "rows", { compare })}
        />
        {split.error && <span className="error small">{split.error}</span>}
        {tried && !split.error && split.argv.length === 0 && <span className="error small">Type a command first.</span>}
        <span className="muted small">
          {output === "rows" ? "Table: one column per field gvnix reports." : "Text: the lines the command prints, as in a terminal."}
        </span>
      </div>
    </form>
  );
}
