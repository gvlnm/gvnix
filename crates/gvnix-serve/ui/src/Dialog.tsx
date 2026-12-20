// A small modal dialog (Esc or the backdrop closes it), and the "save as your own snippet" one.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Close } from "./icons";

export function Dialog(p: { title: ReactNode; onClose: () => void; children: ReactNode; footer?: ReactNode; wide?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") p.onClose();
    };
    window.addEventListener("keydown", k);
    // focus the first field, else the dialog itself
    const f = box.current?.querySelector<HTMLElement>("input, select, textarea") ?? box.current;
    f?.focus();
    return () => window.removeEventListener("keydown", k);
  }, []);
  // in <body>: outside any <form> of the page (no nested forms)
  return createPortal(
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && p.onClose()}>
      <div className={"dialog" + (p.wide ? " wide" : "")} role="dialog" aria-modal="true" ref={box} tabIndex={-1}>
        <div className="dialog-head">
          <h2>{p.title}</h2>
          <button type="button" className="icon-btn" onClick={p.onClose} aria-label="Close" title="Close (Esc)">
            <Close size={14} />
          </button>
        </div>
        <div className="dialog-body">{p.children}</div>
        {p.footer && <div className="dialog-foot">{p.footer}</div>}
      </div>
    </div>,
    document.body,
  );
}

/** Asks for a name, then saves. With `onDiscard` (closing a changed tab) it is the 3-way
 *  question: Save as… / Discard / Cancel. */
export function SaveDialog(p: {
  question?: string;
  initialName: string;
  busy?: boolean;
  error?: string | null;
  onSave: (name: string) => void;
  onDiscard?: () => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState(p.initialName);
  return (
    <Dialog
      title={p.question ?? "Save as your own snippet"}
      onClose={p.onCancel}
      footer={
        <>
          <button type="button" className="primary" disabled={p.busy || !name.trim()} onClick={() => p.onSave(name.trim())}>
            {p.busy ? "Saving…" : p.onDiscard ? "Save as…" : "Save"}
          </button>
          {p.onDiscard && (
            <button type="button" className="secondary" onClick={p.onDiscard}>
              Discard
            </button>
          )}
          <button type="button" className="secondary" onClick={p.onCancel}>
            Cancel
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          e.stopPropagation(); // React events bubble out of a portal to the page's form
          if (name.trim() && !p.busy) p.onSave(name.trim());
        }}
      >
        <label className="field wide">
          <span>Name</span>
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} />
          <small className="muted">It appears under Snippets: User, with the command and the values you typed.</small>
        </label>
        {p.error && <p className="error small">{p.error}</p>}
      </form>
    </Dialog>
  );
}
