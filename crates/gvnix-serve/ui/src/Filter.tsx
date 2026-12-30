// The filter builder: groups and conditions in place of SQL. The server reads the command into
// them and writes them back (filter.rs); a change here gives the tab a changed command.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, runStream, type RunBody } from "./api";
import { t, type Key } from "./i18n";
import { Close } from "./icons";
import * as m from "./filterModel";
import type { Cond, Field, Filter as Model, Group, Node, Val } from "./filterModel";

interface Ctx {
  applet: string;
  fields: Field[];
  form: m.FormValue;
  wrong: { id?: number; text: string } | null;
  focus: { current: number | null };
  update: (id: number, f: (n: Node) => Node | null) => void;
  root: Group;
}

export interface FilterProps {
  /** the command as it is now, and as the snippet has it (a typed command: as it was here) */
  command: string;
  applet: string;
  /** the request for a command, as for a run */
  body: (command: string) => RunBody | null;
  form: m.FormValue;
  onCommand: (command: string) => void;
  onUndo?: () => void;
  /** a change is not in the command yet, or it is wrong */
  onState: (s: "ready" | "pending" | "wrong") => void;
  onClose: () => void;
}

export function FilterBuilder(p: FilterProps) {
  // what was read, and from which command: every write starts from it
  const [read, setRead] = useState<{ command: string; fields: Field[]; sorts: string[] } | null>(null);
  const [model, setModel] = useState<Model | null>(null);
  const [sql, setSql] = useState("");
  const [cannot, setCannot] = useState<string | null>(null);
  const [wrong, setWrong] = useState<{ id?: number; text: string } | null>(null);
  const [count, setCount] = useState<{ body: RunBody } | null>(null);
  const written = useRef<string | null>(null);
  const focus = useRef<number | null>(null);
  const changed = useRef(0);
  const [edits, setEdits] = useState(0);

  // the command, unless this panel wrote it
  useEffect(() => {
    if (written.current === p.command) return;
    let live = true;
    const wait = setTimeout(async () => {
      const body = p.body(p.command);
      if (!body) return;
      try {
        const r = await api<m.ReadAnswer>("POST", "/api/filter/read", body);
        if (!live) return;
        written.current = p.command;
        changed.current = 0;
        setWrong(null);
        setCount(null);
        p.onState("ready");
        if (!r.can) {
          setCannot(r.why);
          setModel(null);
          return;
        }
        setCannot(null);
        setRead({ command: p.command, fields: r.fields, sorts: r.sorts });
        setModel({ ...r.filter, root: m.numbered(r.filter.root) });
        setSql(r.sql);
      } catch (x) {
        if (live) setCannot((x as Error).message);
      }
    }, read ? 300 : 0);
    return () => {
      live = false;
      clearTimeout(wait);
    };
  }, [p.command]);

  // a change: into the command, a moment after the last one
  useEffect(() => {
    if (!changed.current || !model || !read) return;
    let live = true;
    const wait = setTimeout(async () => {
      const root = m.ready(model.root);
      const limit = model.limit && !m.isBlank(model.limit) ? model.limit : null;
      try {
        const r = await api<m.WriteAnswer>("POST", "/api/filter/write", { ...p.body(read.command), filter: { ...model, root, limit } });
        if (!live) return;
        if (r.wrong) {
          setWrong({ id: r.wrong.code === "limit" || r.wrong.code === "sort" ? undefined : m.at(root, r.wrong.at), text: m.sayWrong(r.wrong) });
          p.onState("wrong");
          return;
        }
        setWrong(null);
        setSql(r.sql);
        written.current = r.command;
        p.onCommand(r.command);
        p.onState("ready");
      } catch (x) {
        if (!live) return;
        setWrong({ text: (x as Error).message });
        p.onState("wrong");
      }
    }, 250);
    return () => {
      live = false;
      clearTimeout(wait);
    };
  }, [edits]);

  const edit = (f: (x: Model) => Model) => {
    changed.current++;
    setModel((x) => (x ? f(x) : x));
    setEdits((n) => n + 1);
    setCount(null);
    p.onState("pending");
  };

  const countNow = async () => {
    if (!model || !read) return;
    try {
      const r = await api<m.WriteAnswer>("POST", "/api/filter/write", { ...p.body(read.command), filter: { ...model, root: m.ready(model.root) } });
      if (r.wrong) return;
      const body = p.body(r.count);
      if (body) setCount({ body });
    } catch (x) {
      setWrong({ text: (x as Error).message });
    }
  };

  const frame = (inside: ReactNode) => (
    <div className="filter" role="group" aria-label={t("filter.open")}>
      <button type="button" className="icon-btn filter-close" onClick={p.onClose} aria-label={t("filter.close")} title={t("filter.close")}>
        <Close size={14} />
      </button>
      {inside}
    </div>
  );
  if (cannot !== null) return frame(<p className="muted">{t("filter.cannot", { why: cannot })}</p>);
  if (!model || !read) return frame(<p className="muted">…</p>);

  const ctx: Ctx = {
    applet: p.applet,
    fields: read.fields,
    form: p.form,
    wrong,
    focus,
    root: model.root,
    update: (id, f) => edit((x) => ({ ...x, root: m.change(x.root, id, f) })),
  };
  const lim = model.limit && ("param" in model.limit ? p.form(model.limit.param)?.value : "number" in model.limit ? model.limit.number : "");
  const limit = lim && /^\d+$/.test(lim) ? Number(lim) : null;
  return frame(
    <>
      <GroupBox g={model.root} ctx={ctx} top />
      <SortRow model={model} edit={edit} ctx={ctx} sorts={read.sorts} />
      {wrong && wrong.id === undefined && <p className="error small">{wrong.text}</p>}
      <div className="filter-means">
        <p>
          <b>{t("filter.means")}</b> {m.sayFilter(model, read.fields, p.applet, p.form)}
        </p>
        <details>
          <summary className="muted small">{t("filter.sql")}</summary>
          <pre>{sql || t("filter.sql.none")}</pre>
        </details>
      </div>
      <div className="actions">
        {count ? (
          <Count body={count.body} limit={limit} onStop={() => setCount(null)} />
        ) : (
          <button type="button" className="secondary" disabled={wrong !== null} onClick={countNow} title={t("filter.count.title")}>
            {t("filter.count")}
          </button>
        )}
        {p.onUndo && (
          <button type="button" className="link-btn" onClick={p.onUndo} title={t("filter.undo.title")}>
            {t("filter.undo")}
          </button>
        )}
      </div>
    </>,
  );
}

/** Runs the command that counts; gone, it stops. */
function Count({ body, limit, onStop }: { body: RunBody; limit: number | null; onStop: () => void }) {
  const [said, setSaid] = useState<{ n?: number; error?: string }>({});
  useEffect(() => {
    const ctl = new AbortController();
    let run: string | undefined;
    let n: number | undefined;
    let error: string | undefined;
    runStream(body, ctl.signal, (e) => {
      if (e.type === "queued") run = e.ticket;
      if (e.type === "start") run = e.id;
      if (e.type === "rows" && e.rows[0]) n = Number(e.rows[0].matches);
      if (e.type === "end" && n === undefined) error = e.stderr || t("wrong.other", { why: "no answer" });
    }).then(
      () => setSaid(n === undefined ? { error } : { n }),
      (x) => (x as Error).name !== "AbortError" && setSaid({ error: (x as Error).message }),
    );
    return () => {
      ctl.abort();
      if (run && n === undefined) api("POST", "/api/cancel", { id: run }).catch(() => undefined);
    };
  }, [body]);
  if (said.error !== undefined) return <span className="error small">{said.error}</span>;
  if (said.n !== undefined) return <span className="filter-count" role="status">{m.sayMatches(said.n, limit)}</span>;
  return (
    <span className="filter-count" role="status">
      <span className="spinner" /> {t("filter.counting")}{" "}
      <button type="button" className="link-btn" onClick={onStop}>
        {t("filter.count.stop")}
      </button>
    </span>
  );
}

/** A sentence of the language file with an element in the place of {join}. */
function Around({ text, children }: { text: string; children: ReactNode }) {
  const [a, b] = text.split("{join}");
  return (
    <>
      {a && <span>{a.trim()}</span>}
      {children}
      {b && <span>{b.trim()}</span>}
    </>
  );
}

function Remove({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className="icon-btn small" onClick={onClick} aria-label={t("filter.remove")} title={t("filter.remove")}>
      <Close size={14} />
    </button>
  );
}

function GroupBox({ g, ctx, top }: { g: Group; ctx: Ctx; top?: boolean }) {
  const set = (f: (g: Group) => Node | null) => ctx.update(g.id!, (n) => (n.kind === "group" ? f(n) : n));
  const add = (n: Node) => {
    ctx.focus.current = n.id!;
    set((x) => ({ ...x, items: [...x.items, n] }));
  };
  const first = () => m.newCond(ctx.fields.find((f) => m.hasLabel(f.name, ctx.applet) && !f.made && f.name === "name") ?? ctx.fields.find((f) => m.hasLabel(f.name, ctx.applet)) ?? ctx.fields[0], ctx.applet);
  return (
    <div className={top ? "filter-top" : "filter-group"} role="group" aria-label={t("filter.group", { join: t(`join.${g.join}` as Key) })}>
      <div className="filter-row">
        <Around text={top ? t("filter.show") : t("filter.group")}>
          <select value={g.join} aria-label={t("filter.how-join")} onChange={(e) => set((x) => ({ ...x, join: e.target.value as m.Join, unknown: e.target.value === "none" ? (x.unknown ?? true) : false }))}>
            {(["all", "any", "none"] as const).map((j) => (
              <option key={j} value={j}>
                {t(`join.${j}` as Key)}
              </option>
            ))}
          </select>
        </Around>
        {g.join === "none" && <Unknown on={!!g.unknown} onChange={(unknown) => set((x) => ({ ...x, unknown }))} />}
        {!top && (
          <>
            <span className="spacer" />
            <Remove onClick={() => set(() => null)} />
          </>
        )}
      </div>
      {top && g.items.length === 0 && <p className="muted small">{t("filter.empty")}</p>}
      {g.items.map((n) =>
        n.kind === "group" ? (
          <GroupBox key={n.id} g={n} ctx={ctx} />
        ) : n.kind === "sql" ? (
          <div key={n.id} className="filter-row">
            <code className="filter-kept" title={t("filter.kept")}>
              {n.text}
            </code>
            <span className="muted small">{t("filter.kept")}</span>
            <span className="spacer" />
            <Remove onClick={() => ctx.update(n.id!, () => null)} />
          </div>
        ) : (
          <CondRow key={n.id} c={n} ctx={ctx} />
        ),
      )}
      <div className="filter-add">
        <button type="button" className="link-btn" onClick={() => add(first())}>
          {t("filter.condition")}
        </button>
        {m.depth(ctx.root, g.id!) < 3 && (
          <button type="button" className="link-btn" onClick={() => add({ id: m.newId(), kind: "group", join: "any", items: [first()] })}>
            {t("filter.add-group")}
          </button>
        )}
      </div>
    </div>
  );
}

function Unknown({ on, onChange }: { on: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="filter-check" title={t("filter.unknown.title")}>
      <input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked)} /> {t("filter.unknown")}
    </label>
  );
}

function FieldSelect({ value, names, ctx, onChange, label, auto, children }: { value: string; names: string[]; ctx: Ctx; onChange: (f: string) => void; label: string; auto?: boolean; children?: ReactNode }) {
  const [often, more] = [true, false].map((l) => names.filter((n) => m.hasLabel(n, ctx.applet) === l));
  const options = (v: string[]) =>
    v.map((n) => (
      <option key={n} value={n} title={ctx.fields.find((f) => f.name === n)?.doc}>
        {m.fieldChoice(n, ctx.applet)}
      </option>
    ));
  return (
    <select className="filter-field" value={value} aria-label={label} autoFocus={auto} onChange={(e) => onChange(e.target.value)}>
      {children}
      {often.length && more.length ? (
        <>
          <optgroup label={t("filter.common")}>{options(often)}</optgroup>
          <optgroup label={t("filter.more")}>{options(more)}</optgroup>
        </>
      ) : (
        options(names)
      )}
    </select>
  );
}

function CondRow({ c, ctx }: { c: Cond; ctx: Ctx }) {
  const field = ctx.fields.find((f) => f.name === c.field);
  const choices = m.choicesOf(c.field, ctx.applet);
  const set = (f: (c: Cond) => Cond) => ctx.update(c.id!, (n) => (n.kind === "cond" ? f(n) : n));
  const auto = useRef(ctx.focus.current === c.id);
  useEffect(() => {
    if (ctx.focus.current === c.id) ctx.focus.current = null;
  }, []);
  const ops = m.opsOf(field, choices.length > 0);
  if (!ops.includes(c.op)) ops.push(c.op);
  const wrong = ctx.wrong?.id === c.id ? ctx.wrong!.text : null;
  const option = (o: m.Op) => (
    <option key={o} value={o}>
      {t(`op.${o}` as Key)}
    </option>
  );
  const advanced: m.Op[] = ops.filter((o) => o === "matches" || o === "not_matches");
  const value = (i: number, v: Val) => set((x) => ({ ...x, values: x.values.map((o, k) => (k === i ? v : o)) }));
  return (
    <div className={"filter-cond" + (wrong ? " missing" : "")}>
      <div className="filter-row">
        <FieldSelect
          value={c.field}
          names={ctx.fields.map((f) => f.name)}
          ctx={ctx}
          label={t("filter.field")}
          auto={auto.current}
          onChange={(name) => {
            const f = ctx.fields.find((x) => x.name === name)!;
            const fresh = m.newCond(f, ctx.applet);
            // the same question of another field, unless it cannot be asked of it
            set((x) => (field?.kind === f.kind && !choices.length && !m.choicesOf(name, ctx.applet).length && !name.startsWith("ext(") ? m.shaped({ ...x, field: name }, f, ctx.applet) : { ...fresh, id: x.id }));
          }}
        />
        <select className={"filter-op" + (advanced.includes(c.op) ? " wide" : "")} value={c.op} aria-label={t("filter.op")} onChange={(e) => set((x) => m.shaped({ ...x, op: e.target.value as m.Op, unknown: x.unknown ?? true }, field, ctx.applet))}>
          {ops.filter((o) => !advanced.includes(o)).map(option)}
          {advanced.length > 0 && <optgroup label={t("filter.advanced")}>{advanced.map(option)}</optgroup>}
        </select>
        {m.valuesOf(c.op) === "list" ? (
          <ListInput c={c} choices={choices} number={field?.kind === "number"} onChange={(values) => set((x) => ({ ...x, values }))} />
        ) : (
          c.values.map((v, i) => (
            <span key={i} className="filter-value">
              {i > 0 && <span>{t("filter.and")}</span>}
              <ValueInput v={v} c={c} field={field} choices={choices} second={i > 0} ctx={ctx} onChange={(n) => value(i, n)} />
            </span>
          ))
        )}
        {m.takesCase(c, field, choices.length > 0) && (
          <label className="filter-check" title={t("filter.any-case.title")}>
            <input type="checkbox" checked={!!c.any_case} onChange={(e) => set((x) => ({ ...x, any_case: e.target.checked }))} /> {t("filter.any-case")}
          </label>
        )}
        {m.isNegative(c.op) && <Unknown on={!!c.unknown} onChange={(unknown) => set((x) => ({ ...x, unknown }))} />}
        <span className="spacer" />
        <Remove onClick={() => ctx.update(c.id!, () => null)} />
      </div>
      {wrong ? <p className="error small">{wrong}</p> : !m.isReady(c) && <p className="muted small">{t("filter.not-used")}</p>}
    </div>
  );
}

function Linked({ name, ctx, onOwn }: { name: string; ctx: Ctx; onOwn: (value: string) => void }) {
  const p = ctx.form(name);
  return (
    <span className="filter-linked">
      <button
        type="button"
        className="link-btn"
        title={t("filter.from-form.title")}
        onClick={() => document.getElementById(`param-${name}`)?.focus()}
      >
        {t("filter.from-form", { label: p?.label ?? name, value: p?.value ?? "" })}
      </button>
      <button type="button" className="icon-btn small" title={t("filter.own-value")} aria-label={t("filter.own-value")} onClick={() => onOwn(p?.value ?? "")}>
        ✎
      </button>
    </span>
  );
}

function ValueInput(p: { v: Val; c: Cond; field: Field | undefined; choices: [string, string][]; second: boolean; ctx: Ctx; onChange: (v: Val) => void }) {
  const { v, c, field } = p;
  const label = t("filter.value");
  if ("param" in v) {
    const text = field?.kind === "text" || field?.kind === "list";
    return <Linked name={v.param} ctx={p.ctx} onOwn={(x) => p.onChange(text ? { text: x } : { number: x })} />;
  }
  if ("time" in v) {
    const day = m.dayOf(v.time, p.second);
    return day === null ? (
      <input type="text" className="mono" value={v.time} aria-label={label} onChange={(e) => p.onChange({ time: e.target.value })} />
    ) : (
      <input type="date" value={day} aria-label={label} onChange={(e) => p.onChange({ time: m.timeOf(e.target.value, p.second) })} />
    );
  }
  if ("number" in v) {
    const [n, u] = m.splitNumber(v.number);
    const units = m.unitsOf(field, c.op);
    if (u && !units.includes(u)) units.push(u);
    // an empty box keeps the unit that was chosen
    const unit = u || (units.length && !units.includes("") ? (units.includes("m") ? "m" : units[0]) : units.includes("M") && n === "" ? "M" : "");
    return (
      <>
        <input type="text" inputMode="decimal" className="filter-number" value={n} aria-label={label} onChange={(e) => p.onChange({ number: e.target.value.trim() + unit })} />
        {units.length > 0 && (
          <select value={unit} aria-label={t("filter.unit")} onChange={(e) => p.onChange({ number: n + e.target.value })}>
            {units.map((x) => (
              <option key={x} value={x}>
                {m.unitLabel(x)}
              </option>
            ))}
          </select>
        )}
      </>
    );
  }
  if (p.choices.length) {
    const own = p.choices.some((x) => x[0] === v.text) ? [] : [[v.text, v.text] as [string, string]];
    return (
      <select value={v.text} aria-label={label} onChange={(e) => p.onChange({ text: e.target.value })}>
        {[...own, ...p.choices].map(([x, word]) => (
          <option key={x} value={x}>
            {word}
          </option>
        ))}
      </select>
    );
  }
  const re = c.op === "matches" || c.op === "not_matches";
  return (
    <input
      type="text"
      className={re ? "mono" : ""}
      spellCheck={false}
      autoCapitalize="off"
      autoComplete="off"
      placeholder={re ? t("filter.regexp") : undefined}
      value={v.text}
      aria-label={label}
      onChange={(e) => p.onChange({ text: e.target.value })}
    />
  );
}

/** Several values: boxes to tick when they are known, else words with commas. */
function ListInput({ c, choices, number, onChange }: { c: Cond; choices: [string, string][]; number: boolean; onChange: (v: Val[]) => void }) {
  const texts = c.values.map((v) => ("text" in v ? v.text : "number" in v ? v.number : ""));
  const [typed, setTyped] = useState(m.joinList(texts));
  if (choices.length) {
    const all = [...choices, ...texts.filter((x) => !choices.some((o) => o[0] === x)).map((x) => [x, x] as [string, string])];
    return (
      <span className="filter-choices">
        {all.map(([x, word]) => (
          <label key={x} className="filter-check">
            <input type="checkbox" checked={texts.includes(x)} onChange={(e) => onChange(all.map((o) => o[0]).filter((o) => (o === x ? e.target.checked : texts.includes(o))).map((text) => ({ text })))} /> {word}
          </label>
        ))}
      </span>
    );
  }
  return (
    <input
      type="text"
      className="filter-list"
      spellCheck={false}
      autoCapitalize="off"
      autoComplete="off"
      placeholder={number ? undefined : t("filter.list")}
      value={typed}
      aria-label={t("filter.value")}
      onChange={(e) => {
        setTyped(e.target.value);
        onChange(m.splitList(e.target.value, c.field).map((x) => (number ? { number: x } : { text: x })));
      }}
    />
  );
}

function SortRow({ model, edit, ctx, sorts }: { model: Model; edit: (f: (x: Model) => Model) => void; ctx: Ctx; sorts: string[] }) {
  const names = sorts.length ? sorts : ctx.fields.map((f) => f.name);
  const kind = (n: string) => ctx.fields.find((f) => f.name === n)?.kind;
  const down = (n: string) => !["text", "list"].includes(kind(n) ?? "number");
  const set = (i: number, s: m.Sort | null) => edit((x) => ({ ...x, sort: s === null ? x.sort.filter((_, k) => k !== i) : i < x.sort.length ? x.sort.map((o, k) => (k === i ? s : o)) : [...x.sort, s] }));
  const rows: (m.Sort | null)[] = model.sort.length ? model.sort : [null];
  const limit = model.limit;
  return (
    <div className="filter-row filter-sort">
      <b>{t("filter.sort")}</b>
      {rows.map((s, i) =>
        s && "sql" in s ? (
          <span key={i} className="filter-value">
            <code className="filter-kept" title={t("filter.kept")}>
              {s.sql}
            </code>
            <Remove onClick={() => set(i, null)} />
          </span>
        ) : (
          <span key={i} className="filter-value">
            <FieldSelect value={s?.by.field ?? ""} names={s && !names.includes(s.by.field) ? [s.by.field, ...names] : names} ctx={ctx} label={t("filter.sort")} onChange={(f) => set(i, f ? { by: { field: f, desc: down(f) } } : null)}>
              <option value="">{t("filter.no-sort")}</option>
            </FieldSelect>
            {s && (
              <select value={s.by.desc ? "down" : "up"} aria-label={t("filter.op")} onChange={(e) => set(i, { by: { ...s.by, desc: e.target.value === "down" } })}>
                {[true, false].map((d) => (
                  <option key={String(d)} value={d ? "down" : "up"}>
                    {m.direction(kind(s.by.field), d)}
                  </option>
                ))}
              </select>
            )}
          </span>
        ),
      )}
      {model.sort.length > 0 && model.sort.length < 4 && (
        <button type="button" className="link-btn small" onClick={() => set(model.sort.length, { by: { field: names[0], desc: down(names[0]) } })}>
          {t("filter.then-by")}
        </button>
      )}
      <span className="filter-value">
        <span>{t("filter.limit")}</span>
        {limit && "param" in limit ? (
          <Linked name={limit.param} ctx={ctx} onOwn={(number) => edit((x) => ({ ...x, limit: { number } }))} />
        ) : (
          <input
            type="text"
            inputMode="numeric"
            className="filter-number"
            placeholder={t("filter.limit.none")}
            value={limit && "number" in limit ? limit.number : ""}
            aria-label={t("filter.limit")}
            onChange={(e) => edit((x) => ({ ...x, limit: e.target.value.trim() ? { number: e.target.value.trim() } : null }))}
          />
        )}
      </span>
    </div>
  );
}
