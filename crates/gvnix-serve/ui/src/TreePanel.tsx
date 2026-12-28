// L2: the tree (groups, then categories that open and close, then items) with a search box.

import { useEffect, useState } from "react";
import type { Tree, TreeGroup } from "./api";
import { CategoryIcon, Chevron, Search } from "./icons";
import { ImportSnippet } from "./Versions";

const KEY = "gvnix.playground.open";
const GROUP_TITLE: Record<string, string> = {
  frequent: "Frequently used",
  system: "Snippets: System",
  user: "Snippets: User",
  public: "Snippets: Public",
};

function loadOpen(): Set<string> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (Array.isArray(v)) return new Set(v.filter((x) => typeof x === "string"));
  } catch {
    /* default */
  }
  return new Set(["frequent/*"]);
}

export function TreePanel(p: {
  className: string;
  tree: Tree | undefined;
  loading: boolean;
  error: string | null;
  selected: { key: string; from?: string } | null;
  freeActive: boolean;
  snapshotsActive: boolean;
  onSnapshots: () => void;
  indexesActive: boolean;
  onIndexes: () => void;
  activityActive: boolean;
  /** the log of one category, or ("") of all */
  onActivity: (category: string) => void;
  /** the category whose page is shown */
  category: string | null;
  onCategory: (id: string, title: string) => void;
  settingsActive: boolean;
  onSettings: () => void;
  onOpen: (key: string, title: string, category: string, from: string) => void;
  onFree: () => void;
}) {
  const [open, setOpen] = useState(loadOpen);
  const [q, setQ] = useState("");
  useEffect(() => {
    localStorage.setItem(KEY, JSON.stringify([...open]));
  }, [open]);
  // the selected item's category opens by itself
  useEffect(() => {
    if (!p.selected || !p.tree) return;
    const g = p.tree.groups.find((g) => g.id === p.selected!.from) ?? p.tree.groups.find((g) => g.id !== "frequent");
    const c = g?.categories.find((c) => c.items.some((i) => i.key === p.selected!.key));
    if (g && c) {
      const id = `${g.id}/${c.id}`;
      setOpen((o) => (o.has(id) || o.has(`${g.id}/*`) ? o : new Set(o).add(id)));
    }
  }, [p.selected?.key, p.selected?.from, p.tree]);

  const isOpen = (g: string, c: string) => open.has(`${g}/${c}`) || (open.has(`${g}/*`) && !open.has(`${g}/!${c}`));
  const toggle = (g: string, c: string) =>
    setOpen((o) => {
      const n = new Set(o);
      if (isOpen(g, c)) {
        n.delete(`${g}/${c}`);
        if (n.has(`${g}/*`)) n.add(`${g}/!${c}`);
      } else {
        n.add(`${g}/${c}`);
        n.delete(`${g}/!${c}`);
      }
      return n;
    });

  const needle = q.trim().toLowerCase();
  const filter = (g: TreeGroup): TreeGroup =>
    needle
      ? {
          ...g,
          categories: g.categories
            .map((c) => ({ ...c, items: c.items.filter((i) => i.title.toLowerCase().includes(needle) || i.applet.toLowerCase() === needle) }))
            .filter((c) => c.items.length),
        }
      : g;

  const groups = p.tree?.groups.map(filter) ?? [];
  const nothing = needle && groups.every((g) => g.categories.length === 0);

  return (
    <aside className={"l2 " + p.className} aria-label="Things to look at">
      <div className="l2-top">
        <label className="search">
          <Search size={14} />
          <input type="search" placeholder="Search" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Search the items" />
        </label>
        <button className={"free-entry" + (p.freeActive ? " selected" : "")} onClick={p.onFree}>
          <CategoryIcon category="command" size={15} /> Type a command
        </button>
        <button className={"free-entry" + (p.snapshotsActive ? " selected" : "")} onClick={p.onSnapshots}>
          <CategoryIcon category="snapshots" size={15} /> Snapshots
        </button>
        <button className={"free-entry" + (p.indexesActive ? " selected" : "")} onClick={p.onIndexes}>
          <CategoryIcon category="locate" size={15} /> File indexes
        </button>
        <button className={"free-entry" + (p.activityActive ? " selected" : "")} onClick={() => p.onActivity("")}>
          <CategoryIcon category="logs" size={15} /> Activity
        </button>
        <button className={"free-entry" + (p.settingsActive ? " selected" : "")} onClick={p.onSettings}>
          <CategoryIcon category="settings" size={15} /> Settings
        </button>
      </div>
      <div className="l2-scroll">
        {p.loading && <p className="muted pad">Loading…</p>}
        {p.error && <p className="error pad">{p.error}</p>}
        {nothing && <p className="muted pad">Nothing matches “{q.trim()}”.</p>}
        {groups.map((g) => {
          if (needle && g.categories.length === 0) return null;
          // the same item shows twice when searching (Frequently used and System): once is enough
          if (needle && g.id === "frequent") return null;
          return (
            <section key={g.id} className="group">
              <h2>{GROUP_TITLE[g.id] ?? g.title}</h2>
              {g.id === "user" && !needle && <ImportSnippet />}
              {g.categories.length === 0 && <EmptyGroup g={g} />}
              {g.categories.map((c) => {
                const o = !!needle || isOpen(g.id, c.id);
                return (
                  <div key={c.id} className="cat">
                    <button type="button" className="icon-btn cat-log" aria-label={`Activity: ${c.title}`} title={`What was asked and deleted here: ${c.title}`} onClick={() => p.onActivity(c.id)}>
                      <CategoryIcon category="logs" size={13} />
                    </button>
                    <div className="cat-row">
                      <button type="button" className="icon-btn cat-fold" aria-expanded={o} aria-label={o ? `Close ${c.title}` : `Open ${c.title}`} onClick={() => toggle(g.id, c.id)}>
                        <Chevron open={o} size={14} />
                      </button>
                      <button
                        className={"cat-head" + (p.category === c.id ? " selected" : "")}
                        title={`${c.title}: all questions, with what they answer`}
                        onClick={() => {
                          // its questions show on the right; here they open, and close with a second click
                          if (!needle && (!o || p.category === c.id)) toggle(g.id, c.id);
                          p.onCategory(c.id, c.title);
                        }}
                      >
                        <CategoryIcon category={c.id} size={15} />
                        <span>{c.title}</span>
                        <span className="n">{c.items.length}</span>
                      </button>
                    </div>
                    {o && (
                      <ul>
                        {c.items.map((i) => {
                          const sel = p.selected?.key === i.key && (p.selected.from === g.id || needle !== "");
                          return (
                            <li key={i.key}>
                              <button
                                className={"item" + (sel ? " selected" : "")}
                                title={i.help ? `${i.title}: ${i.help}` : i.title}
                                onClick={() => p.onOpen(i.key, i.title, i.category || c.id, g.id)}
                              >
                                {i.title}
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </div>
                );
              })}
            </section>
          );
        })}
      </div>
    </aside>
  );
}

function EmptyGroup({ g }: { g: TreeGroup }) {
  if (g.id === "user")
    return <p className="quiet">Nothing here yet. Open any item and press “Save as my snippet” to keep your own version.</p>;
  if (g.id === "public")
    return <p className="quiet">{g.verified_by ? "The signed public bundle has no snippets." : "No signed public snippets yet."}</p>;
  if (g.id === "frequent") return <p className="quiet">The items you run most will show here.</p>;
  return <p className="quiet">Nothing here.</p>;
}
