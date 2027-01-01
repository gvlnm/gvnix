import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, get, openAtSettings, runStream, session, snippetUrl, SIGNED_OUT, ApiError, type Info, type RunBody, type SnippetInfo, type Tree, type WhoAmI } from "./api";
import { count, lightOf, runSummary } from "./format";
import { ownCopy, saveOwn, suggestedName } from "./snippetSave";
import { Dialog, SaveDialog } from "./Dialog";
import { addColumns, noteKinds } from "./ndjson";
import { loadTabs, MAX_TABS, newId, saveTabs, sendTabs, type RunState, type Saved, type Tab } from "./tabs";
import { loadTheme, nextTheme, showTheme, type Theme } from "./theme";
import { TabStrip } from "./TabStrip";
import { TreePanel } from "./TreePanel";
import { FreeForm, SnippetForm } from "./ItemForm";
import { ResultView } from "./ResultView";
import { SnapshotsForm } from "./Snapshots";
import { IndexesForm } from "./Indexes";
import { Activity } from "./Activity";
import { Category } from "./Category";
import { Terminal, TERMINAL } from "./Terminal";
import { Notices, Settings, StoredLine, showWhyHttp } from "./Settings";
import { Auto, Lock, Logo, Menu, Moon, Sun } from "./icons";

/** Signed in or not: the token from the address, or a password sign-in. */
export function App() {
  const [, force] = useState(0);
  useEffect(() => {
    const f = () => force((n) => n + 1);
    window.addEventListener(SIGNED_OUT, f);
    return () => window.removeEventListener(SIGNED_OUT, f);
  }, []);
  const info = useQuery({ queryKey: ["info"], queryFn: () => get<Info>("/api/info") });
  if (info.isPending) return <div className="center muted">Loading…</div>;
  if (info.isError)
    return (
      <div className="center">
        <div className="card">
          <h1>The playground cannot reach its server</h1>
          <p>Start it again with <code>gvnix serve</code> and open the address it prints.</p>
        </div>
      </div>
    );
  if (!session.get()) {
    return info.data.mode === "password" ? <SignIn onDone={() => force((n) => n + 1)} /> : <NoKey />;
  }
  return <WithTabs mode={info.data.mode} />;
}

/** The tabs of the last time come first. */
function WithTabs({ mode }: { mode: Info["mode"] }) {
  const tabs = useQuery({ queryKey: ["tabs"], queryFn: () => loadTabs(mode === "token"), staleTime: Infinity, gcTime: Infinity });
  return tabs.data ? <Playground mode={mode} tabs={tabs.data} /> : <div className="center muted">Loading…</div>;
}

function NoKey() {
  return (
    <div className="center">
      <div className="card">
        <Logo size={36} className="accent" />
        <h1>Open the address gvnix serve printed</h1>
        <p>
          For your safety this page needs a key. When you start <code>gvnix serve</code>, it prints an address like
        </p>
        <p>
          <code>http://127.0.0.1:8090/#token=…</code>
        </p>
        <p>Open that whole address (it contains the key). The key is new each time the server starts.</p>
      </div>
    </div>
  );
}

function SignIn({ onDone }: { onDone: () => void }) {
  const [pw, setPw] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErr(null);
    try {
      const r = await api<{ token: string }>("POST", "/api/login", { password: pw });
      session.set(r.token);
      onDone();
    } catch (x) {
      const st = x instanceof ApiError ? x.status : 0;
      setErr(st === 401 ? "That password is not right. Try again." : st === 429 ? "Too many wrong tries. Wait a minute, then try again." : (x as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="center">
      <form className="card" onSubmit={submit}>
        <Logo size={36} className="accent" />
        <h1>Sign in to the gvnix playground</h1>
        <p className="muted">Use the password set with <code>gvnix serve --set-password</code>.</p>
        <label className="field">
          <span>Password</span>
          <input type="password" autoFocus autoComplete="current-password" value={pw} onChange={(e) => setPw(e.target.value)} />
        </label>
        {err && <p className="error">{err}</p>}
        <button className="primary" disabled={busy || !pw}>
          {busy ? "Signing in…" : "Sign in"}
        </button>
      </form>
    </div>
  );
}

function ThemeButton({ chosen }: { chosen: Theme | null }) {
  const qc = useQueryClient();
  const [t, setT] = useState<Theme>(loadTheme);
  useEffect(() => {
    if (chosen === null || chosen === loadTheme()) return setT(loadTheme());
    showTheme(chosen);
    setT(chosen);
  }, [chosen]);
  const label = t === "auto" ? "Colours follow your system" : t === "light" ? "Light colours" : "Dark colours";
  return (
    <button
      className="icon-btn"
      title={`${label} (click to change)`}
      aria-label={label}
      onClick={() => {
        const n = nextTheme(t);
        showTheme(n);
        setT(n);
        api("POST", "/api/settings", { key: "page.theme", value: n })
          .then(() => Promise.all(["whoami", "settings"].map((k) => qc.invalidateQueries({ queryKey: [k] }))))
          .catch(() => undefined);
      }}
    >
      {t === "auto" ? <Auto /> : t === "light" ? <Sun /> : <Moon />}
    </button>
  );
}

function Playground({ mode, tabs }: { mode: Info["mode"]; tabs: Saved }) {
  const qc = useQueryClient();
  const who = useQuery({ queryKey: ["whoami"], queryFn: () => get<WhoAmI>("/api/whoami"), staleTime: Infinity });
  const tree = useQuery({ queryKey: ["tree"], queryFn: () => get<Tree>("/api/tree") });
  const [saved, setSaved] = useState<Saved>(tabs);
  const [results, setResults] = useState<Record<string, RunState>>({});
  const runs = useRef(new Map<string, AbortController>());
  const [treeOpen, setTreeOpen] = useState(false);
  const [closing, setClosing] = useState<{ tab: Tab; busy: boolean; error: string | null } | null>(null);
  const anyEdited = saved.tabs.some((t) => t.edited !== undefined);
  // leaving the page with a changed command: the browser asks (the change stays in this browser)
  useEffect(() => {
    if (!anyEdited) return;
    const f = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", f);
    return () => window.removeEventListener("beforeunload", f);
  }, [anyEdited]);

  useEffect(() => {
    if (saved !== tabs) saveTabs(saved, mode === "token");
  }, [saved]);
  useEffect(() => {
    window.addEventListener("pagehide", sendTabs);
    return () => window.removeEventListener("pagehide", sendTabs);
  }, []);
  // closing the page stops what runs
  useEffect(() => {
    const m = runs.current;
    return () => m.forEach((c) => c.abort());
  }, []);

  const active = saved.tabs.find((t) => t.id === saved.active) ?? null;

  // the server's id of each tab's run (its start event): Cancel asks the server to stop it
  // (SIGKILL) before dropping the connection, which a tunnel or proxy may keep open
  const runIds = useRef(new Map<string, string>());
  const stop = useCallback((id: string) => {
    const rid = runIds.current.get(id);
    if (rid) {
      runIds.current.delete(id);
      api("POST", "/api/cancel", { id: rid }).catch(() => undefined);
    }
    runs.current.get(id)?.abort();
    runs.current.delete(id);
  }, []);

  const dropResults = (ids: string[]) =>
    setResults((r) => {
      const n = { ...r };
      for (const id of ids) delete n[id];
      return n;
    });

  /** Adds a tab at the front; the oldest past 8 is dropped (its run stopped). */
  const addTab = (t: Tab) => {
    // past 8, the oldest tab without unsaved changes goes (else the oldest)
    let keep = saved.tabs;
    if (keep.length >= MAX_TABS) {
      const plain = [...keep].reverse().find((x) => x.edited === undefined) ?? keep[keep.length - 1];
      stop(plain.id);
      dropResults([plain.id]);
      keep = keep.filter((x) => x.id !== plain.id);
    }
    const ids = new Set(keep.map((x) => x.id));
    setSaved((s) => ({ tabs: [t, ...s.tabs.filter((x) => ids.has(x.id))], active: t.id }));
  };

  const openItem = (key: string, title: string, category: string, from: string) => {
    setTreeOpen(false);
    if (key === TERMINAL) {
      const have = saved.tabs.find((t) => t.kind === "terminal");
      if (have) setSaved((s) => ({ active: have.id, tabs: s.tabs.map((t) => (t.id === have.id ? { ...t, from } : t)) }));
      else addTab({ id: newId(), kind: "terminal", from, title, category: "command", values: {} });
      return;
    }
    const have = saved.tabs.find((t) => t.kind === "snippet" && t.key === key);
    if (have) {
      // most recent first: bring it to the front
      setSaved((s) => ({ tabs: [{ ...have, from }, ...s.tabs.filter((t) => t.id !== have.id)], active: have.id }));
      return;
    }
    addTab({ id: newId(), kind: "snippet", key, from, title, category, values: {} });
  };

  const openFree = () => {
    setTreeOpen(false);
    const empty = saved.tabs.find((t) => t.kind === "free" && !(t.line ?? "").trim() && !results[t.id]);
    if (empty) {
      setSaved((s) => ({ ...s, active: empty.id }));
      return;
    }
    addTab({ id: newId(), kind: "free", title: "Command", category: "command", values: {}, line: "", output: "rows" });
  };

  const openSnapshots = () => {
    setTreeOpen(false);
    const have = saved.tabs.find((t) => t.kind === "snapshots");
    if (have) setSaved((s) => ({ ...s, active: have.id }));
    else addTab({ id: newId(), kind: "snapshots", title: "Snapshots", category: "snapshots", values: {} });
  };

  const openIndexes = () => {
    setTreeOpen(false);
    const have = saved.tabs.find((t) => t.kind === "indexes");
    if (have) setSaved((s) => ({ ...s, active: have.id }));
    else addTab({ id: newId(), kind: "indexes", title: "File indexes", category: "locate", values: {} });
  };

  const openSettings = () => {
    setTreeOpen(false);
    const have = saved.tabs.find((t) => t.kind === "settings");
    if (have) setSaved((s) => ({ ...s, active: have.id }));
    else addTab({ id: newId(), kind: "settings", title: "Settings", category: "settings", values: {} });
  };
  useEffect(() => {
    if (openAtSettings) openSettings();
  }, []);

  /** One tab for all of them. */
  const openCategory = (id: string, title: string) => {
    setTreeOpen(false);
    const have = saved.tabs.find((t) => t.kind === "category");
    if (have) setSaved((s) => ({ active: have.id, tabs: s.tabs.map((t) => (t.id === have.id ? { ...t, title, category: id, values: { ...t.values, id } } : t)) }));
    else addTab({ id: newId(), kind: "category", title, category: id, values: { id } });
  };

  const openActivity = (category: string) => {
    setTreeOpen(false);
    const have = saved.tabs.find((t) => t.kind === "activity");
    if (have) setSaved((s) => ({ active: have.id, tabs: s.tabs.map((t) => (t.id === have.id ? { ...t, values: { category } } : t)) }));
    else addTab({ id: newId(), kind: "activity", title: "Activity", category: "logs", values: { category } });
  };

  /** Closing a tab whose command was changed asks first. */
  const askClose = (id: string) => {
    const t = saved.tabs.find((x) => x.id === id);
    if (t?.kind === "snippet" && t.edited !== undefined) {
      setClosing({ tab: t, busy: false, error: null });
      return;
    }
    closeTab(id);
  };

  const saveAndClose = async (name: string) => {
    if (!closing) return;
    const t = closing.tab;
    setClosing({ ...closing, busy: true, error: null });
    try {
      const info = await qc.fetchQuery({ queryKey: ["snippet", t.key!], queryFn: () => get<SnippetInfo>(snippetUrl(t.key!)) });
      const copy = ownCopy(info, t.values, t.edited, name);
      const k = await saveOwn(copy, info.own && copy.id === info.snippet.id);
      if (k === null) {
        setClosing({ ...closing, busy: false });
        return;
      }
      await qc.invalidateQueries({ queryKey: ["tree"] });
      await qc.invalidateQueries({ queryKey: ["snippet", k] });
      setClosing(null);
      closeTab(t.id);
    } catch (x) {
      setClosing({ ...closing, busy: false, error: `Could not save: ${(x as Error).message}` });
    }
  };

  const closeTab = (id: string) => {
    stop(id);
    dropResults([id]);
    setSaved((s) => {
      const i = s.tabs.findIndex((t) => t.id === id);
      const tabs = s.tabs.filter((t) => t.id !== id);
      const active = s.active === id ? (tabs[Math.min(i, tabs.length - 1)]?.id ?? null) : s.active;
      return { tabs, active };
    });
  };

  const updateTab = (id: string, f: (t: Tab) => Tab) =>
    setSaved((s) => ({ ...s, tabs: s.tabs.map((t) => (t.id === id ? f(t) : t)) }));

  const patch = (id: string, f: (r: RunState) => RunState) =>
    setResults((all) => (all[id] ? { ...all, [id]: f(all[id]) } : all));

  const run = async (tab: Tab, body: RunBody, output: "rows" | "text") => {
    stop(tab.id);
    const ctl = new AbortController();
    runs.current.set(tab.id, ctl);
    setResults((all) => ({
      ...all,
      [tab.id]: { running: true, started: Date.now(), argv: [], output, columns: output === "text" ? ["line"] : [], rows: [], from: tab.edited ?? "", saving: body.save, indexing: "index" in body ? body.index.name : undefined },
    }));
    try {
      await runStream(body, ctl.signal, (e) => {
        // Cancel takes a waiting one out of the queue by its ticket
        if (e.type === "queued") {
          runIds.current.set(tab.id, e.ticket);
          patch(tab.id, (r) => ({ ...r, waiting: e.before }));
          return;
        }
        if (e.type === "start" && e.id) runIds.current.set(tab.id, e.id);
        if (e.type === "start") patch(tab.id, (r) => ({ ...r, waiting: undefined, started: r.waiting === undefined ? r.started : Date.now(), id: e.id, protected: e.protected ?? null, argv: e.argv, output: e.output, fields: e.fields ?? null, columns: e.output === "text" ? ["line"] : r.columns }));
        else if (e.type === "rows") {
          noteKinds(e.rows, e.kinds);
          patch(tab.id, (r) => ({ ...r, columns: addColumns(r.columns, e.rows), rows: r.rows.concat(e.rows) }));
        } else if (e.type === "lines") patch(tab.id, (r) => ({ ...r, rows: r.rows.concat(e.lines.map((line) => ({ line }))) }));
        else if (e.type === "end") patch(tab.id, (r) => ({ ...r, end: e, running: false }));
      });
      patch(tab.id, (r) => (r.end ? r : { ...r, running: false, error: "The command stopped without a result (the server went away?)." }));
    } catch (x) {
      if ((x as Error).name === "AbortError") patch(tab.id, (r) => ({ ...r, running: false, cancelled: true }));
      else patch(tab.id, (r) => ({ ...r, running: false, error: (x as Error).message }));
    } finally {
      if (runs.current.get(tab.id) === ctl) {
        runs.current.delete(tab.id);
        runIds.current.delete(tab.id);
      }
      // "Frequently used" follows the run counts
      if ("key" in body) qc.invalidateQueries({ queryKey: ["tree"] });
      if ("index" in body) qc.invalidateQueries({ queryKey: ["indexes"] });
      if (body.save || "index" in body) ["snapshots", "stored"].forEach((k) => qc.invalidateQueries({ queryKey: [k] }));
    }
  };

  const signOut = async () => {
    runs.current.forEach((c) => c.abort());
    try {
      await api("POST", "/api/logout");
    } catch {
      /* signed out anyway */
    }
    session.clear();
    window.dispatchEvent(new Event(SIGNED_OUT));
  };

  const result = active ? results[active.id] : undefined;
  const userAt = who.data ? `${who.data.user ?? "?"}@${who.data.host}` : "";

  return (
    <div className="app">
      <header className="topbar">
        <button className="icon-btn only-narrow" onClick={() => setTreeOpen((o) => !o)} aria-label="Show the list of items" title="Show the list of items">
          <Menu />
        </button>
        <Logo size={20} className="accent" />
        <span className="brand">gvnix playground</span>
        <span className="spacer" />
        {userAt && (
          <span className="who" title={who.data?.home ? `home folder ${who.data.home}; gvnix ${who.data.version}` : undefined}>
            {userAt}
          </span>
        )}
        <ThemeButton chosen={who.data?.theme ?? null} />
        {mode === "password" && (
          <button className="link-btn" onClick={signOut}>
            Sign out
          </button>
        )}
      </header>
      <Notices port={who.data?.port_notice} problem={who.data?.problem} onSettings={openSettings} />
      <div className="cols">
        <TabStrip
          tabs={saved.tabs}
          active={saved.active}
          light={(id) => lightOf(results[id])}
          onSelect={(id) => setSaved((s) => ({ ...s, active: id }))}
          onClose={askClose}
          onNewCommand={openFree}
        />
        <TreePanel
          className={treeOpen ? "open" : ""}
          tree={tree.data}
          loading={tree.isPending}
          error={tree.error ? (tree.error as Error).message : null}
          category={active?.kind === "category" ? (active.values.id ?? null) : null}
          onCategory={openCategory}
          selected={active?.kind === "snippet" ? { key: active.key!, from: active.from } : active?.kind === "terminal" ? { key: TERMINAL, from: active.from } : null}
          freeActive={active?.kind === "free"}
          onOpen={openItem}
          onFree={openFree}
          snapshotsActive={active?.kind === "snapshots"}
          onSnapshots={openSnapshots}
          indexesActive={active?.kind === "indexes"}
          onIndexes={openIndexes}
          activityActive={active?.kind === "activity"}
          onActivity={openActivity}
          settingsActive={active?.kind === "settings"}
          onSettings={openSettings}
        />
        <main className="r1">
          {!active ? (
            <Welcome onFree={openFree} />
          ) : active.kind === "activity" ? (
            <section className="h1 whole">
              <Activity
                category={active.values.category ?? ""}
                categories={tree.data?.groups.find((g) => g.id === "system")?.categories ?? []}
                onCategory={(category) => updateTab(active.id, (t) => ({ ...t, values: { category } }))}
              />
            </section>
          ) : active.kind === "terminal" ? (
            <section className="h1 whole">
              <Terminal onSettings={openSettings} />
            </section>
          ) : active.kind === "category" ? (
            <section className="h1 whole">
              <Category
                key={active.values.id}
                id={active.values.id ?? ""}
                tree={tree.data}
                sort={active.values.sort}
                onSort={(sort) => updateTab(active.id, (t) => ({ ...t, values: { ...t.values, sort } }))}
                onOpen={openItem}
                onActivity={openActivity}
              />
            </section>
          ) : active.kind === "settings" ? (
            <section className="h1 whole">
              <Settings onSnapshots={openSnapshots} onIndexes={openIndexes} onActivity={() => openActivity("")} />
            </section>
          ) : (
            <>
              <section className="h1">
                {active.kind === "snippet" ? (
                  <SnippetForm
                    key={active.id}
                    tab={active}
                    running={!!result?.running}
                    onValues={(values) => updateTab(active.id, (t) => ({ ...t, values }))}
                    onTitle={(title) => updateTab(active.id, (t) => (t.title === title ? t : { ...t, title }))}
                    onEdited={(edited) => updateTab(active.id, (t) => ({ ...t, edited }))}
                    onRun={(values, edited, snap) => run(active, { ...(edited ? { snippet: edited, values } : { key: active.key!, values }), ...snap }, "rows")}
                    onCancel={() => stop(active.id)}
                    onOpenKey={(key, title, category, values) => {
                      openItem(key, title, category, "user");
                      setSaved((s) => ({ ...s, tabs: s.tabs.map((t) => (t.key === key ? { ...t, values } : t)) }));
                    }}
                    onDeleted={() => closeTab(active.id)}
                    onIndexes={openIndexes}
                  />
                ) : active.kind === "snapshots" ? (
                  <SnapshotsForm key={active.id} running={!!result?.running} onRun={(b) => run(active, b, "rows")} onCancel={() => stop(active.id)} />
                ) : active.kind === "indexes" ? (
                  <IndexesForm
                    key={active.id}
                    values={active.values}
                    home={who.data?.home ?? null}
                    running={!!result?.running}
                    onValues={(values) => updateTab(active.id, (t) => ({ ...t, values }))}
                    onRun={(b) => run(active, b, "rows")}
                    onCancel={() => stop(active.id)}
                  />
                ) : (
                  <FreeForm
                    key={active.id}
                    tab={active}
                    running={!!result?.running}
                    onChange={(line, output) =>
                      updateTab(active.id, (t) => ({ ...t, line, output, title: line.trim() ? line.trim() : "Command" }))
                    }
                    onRun={(argv, output, snap) => run(active, { argv, output, ...snap }, output)}
                    onCancel={() => stop(active.id)}
                  />
                )}
                {(active.kind === "snapshots" || active.kind === "indexes") && <StoredLine onSettings={openSettings} />}
              </section>
              <ResultView
                key={active.id}
                tab={active}
                result={result}
                onIndexes={openIndexes}
                onDeleted={(run, files, forGood) =>
                  patch(active.id, (r) =>
                    r.id === run ? { ...r, deleted: { ...r.deleted, ...Object.fromEntries(files.map((f) => [f.path, { ...f, forGood }])) } } : r,
                  )
                }
              />
            </>
          )}
        </main>
      </div>
      <StatusBar mode={mode} who={who.data} tree={tree.data} result={result} all={saved.tabs.map((t) => results[t.id])} onWhy={() => { openSettings(); showWhyHttp(); }} />
      {closing && (
        <SaveDialog
          question="Save your changed command as your own snippet?"
          initialName={suggestedName(closing.tab.title)}
          busy={closing.busy}
          error={closing.error}
          onSave={saveAndClose}
          onDiscard={() => {
            const id = closing.tab.id;
            setClosing(null);
            closeTab(id);
          }}
          onCancel={() => setClosing(null)}
        />
      )}
    </div>
  );
}

function StatusBar({ mode, who, tree, result, all, onWhy }: { mode: Info["mode"]; who?: WhoAmI; tree?: Tree; result?: RunState; all: (RunState | undefined)[]; onWhy: () => void }) {
  const lights = all.map(lightOf);
  const [busy, wait] = (["running", "waiting"] as const).map((l) => lights.filter((x) => x === l).length);
  const [showProblems, setShowProblems] = useState(false);
  const https = location.protocol === "https:";
  const here = ["127.0.0.1", "localhost", "[::1]"].includes(location.hostname);
  const n = tree ? snippetCount(tree) : null;
  const problems = tree?.problems ?? [];
  return (
    <footer className="statusbar">
      <button type="button" className={"sb-item sb-link" + (https ? "" : " warn")} onClick={onWhy} title={https ? "The connection is encrypted" : here ? "It never leaves this computer. Click: why http, and how to change it" : "Plain http: the password and every result cross the network in clear"}>
        {(https || !here) && <Lock size={12} open={!https} />} {https ? "https" : "http"} · {!https && here ? "only this computer" : mode === "token" ? "token" : "password"}
      </button>
      {who && <span className="sb-item">{`${who.user ?? "?"}@${who.host}`}</span>}
      <span className="sb-mid">{runSummary(result)}</span>
      {busy + wait > 0 && (
        <span className="sb-item">
          {busy} running{wait > 0 && `, ${wait} waiting`}
        </span>
      )}
      {n !== null && <span className="sb-item">{n === 1 ? "1 snippet" : `${count(n)} snippets`}</span>}
      {problems.length > 0 && (
        <button type="button" className="sb-item sb-problems" onClick={() => setShowProblems(true)}>
          {problems.length === 1 ? "1 problem" : `${problems.length} problems`}
        </button>
      )}
      {who && <span className="sb-item">gvnix {who.version}</span>}
      {showProblems && (
        <Dialog title="Snippets that could not be loaded" onClose={() => setShowProblems(false)}>
          <p className="muted small">These snippet files were skipped. The rest work as usual.</p>
          <ul className="problem-list">
            {problems.map((x, i) => (
              <li key={i}>{x}</li>
            ))}
          </ul>
        </Dialog>
      )}
    </footer>
  );
}

/** Distinct snippets in the tree (Frequently used repeats others). */
function snippetCount(t: Tree): number {
  const keys = new Set<string>();
  for (const g of t.groups) if (g.id !== "frequent") for (const c of g.categories) for (const i of c.items) keys.add(i.key);
  return keys.size;
}

function Welcome({ onFree }: { onFree: () => void }) {
  return (
    <div className="welcome">
      <Logo size={40} className="accent" />
      <h1>Welcome to the gvnix playground</h1>
      <p>Look around your computer without typing commands: how full your disks are, which files are biggest, which programs use the most memory.</p>
      <p>
        Pick an item on the left, adjust it if you like, and press <b>Run</b>. Nothing on your computer is changed unless you ask: “Save snapshot…” keeps what you see, to show later what changed, and files that you tick in a list can go to the Trash or Recycle Bin.
      </p>
      <p className="muted">
        Know a gvnix command already?{" "}
        <button className="link-btn" onClick={onFree}>
          Type a command
        </button>
      </p>
    </div>
  );
}
