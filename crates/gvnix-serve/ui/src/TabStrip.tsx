// L1: side tabs, one per opened item (icon + a short label in a fixed slot).

import type { Tab } from "./tabs";
import type { Light } from "./format";
import { CategoryIcon, Close, Plus } from "./icons";

const SAID: Record<Light, string> = { waiting: "waiting for its turn", running: "running", done: "finished", error: "finished with an error" };

export function TabStrip(p: {
  tabs: Tab[];
  active: string | null;
  light: (id: string) => Light | null;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
  onNewCommand: () => void;
}) {
  return (
    <nav className="l1" aria-label="Opened items">
      <button className="tab new" onClick={p.onNewCommand} title="Type a command yourself">
        <Plus size={15} />
        <span className="tab-label">Command</span>
      </button>
      {p.tabs.length === 0 && <p className="l1-empty">Items you open appear here.</p>}
      {p.tabs.map((t) => (
        <div
          key={t.id}
          className={"tab" + (t.id === p.active ? " active" : "") + (p.light(t.id) === "running" ? " running" : "")}
          role="button"
          tabIndex={0}
          title={(t.edited !== undefined ? `${t.title} (changed, not saved)` : t.title) + ((l) => (l ? ` — ${SAID[l]}` : ""))(p.light(t.id))}
          onClick={() => p.onSelect(t.id)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              p.onSelect(t.id);
            }
          }}
        >
          <span className="tab-icon">
            <CategoryIcon category={t.category} size={15} />
            {((l) => l && <span className={`dot ${l}`} role="img" aria-label={SAID[l]} />)(p.light(t.id))}
          </span>
          <span className="tab-label">
            {t.edited !== undefined && <span className="changed-mark">● </span>}
            {t.title}
          </span>
          <button
            className="tab-close"
            aria-label={`Close ${t.title}`}
            title="Close"
            onClick={(e) => {
              e.stopPropagation();
              p.onClose(t.id);
            }}
          >
            <Close size={12} />
          </button>
        </div>
      ))}
    </nav>
  );
}
