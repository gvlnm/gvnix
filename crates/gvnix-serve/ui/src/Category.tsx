// The page of a category (owner 2026-12-28): its questions with what each one answers, and how
// important each is to the user. Those come first here, in the list on the left and in
// "Frequently used".

import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api, type Tree, type TreeItem } from "./api";
import { questionsOf, sortOf, type Sort } from "./categoryList";
import { count } from "./format";

const FROM = { system: "built in", public: "public", user: "from a file" };

export function Category(p: {
  id: string;
  tree: Tree | undefined;
  sort: string | undefined;
  onSort: (s: Sort) => void;
  onOpen: (key: string, title: string, category: string, from: string) => void;
  onActivity: (category: string) => void;
}) {
  const qc = useQueryClient();
  const [error, setError] = useState<string | null>(null);
  const sort = sortOf(p.sort);
  const items = questionsOf(p.tree, p.id, sort);
  const title = p.tree?.groups.flatMap((g) => g.categories).find((c) => c.id === p.id)?.title ?? p.id;
  const set = async (i: TreeItem, priority: number) => {
    setError(null);
    try {
      await api("PUT", "/api/priority", { key: i.key, priority });
      await qc.invalidateQueries({ queryKey: ["tree"] });
    } catch (x) {
      setError((x as Error).message);
    }
  };
  const head = (s: Sort, text: string, num?: boolean) => (
    <th className={num ? "num" : undefined} aria-sort={sort === s ? (s === "title" ? "ascending" : "descending") : undefined}>
      <button type="button" title={`Sort by ${text.toLowerCase()}`} onClick={() => p.onSort(s)}>
        {text}
        {sort === s && <span className="sort">{s === "title" ? "▲" : "▼"}</span>}
      </button>
    </th>
  );
  return (
    <div className="item-form category">
      <h1 className="title">{title}</h1>
      <p className="help">
        {items.length === 1 ? "One question" : `${items.length} questions`}. Those with a high priority come first, here and in the list on the left.{" "}
        <button type="button" className="link-btn" onClick={() => p.onActivity(p.id)}>
          What was done here
        </button>
      </p>
      {error && <p className="error">{error}</p>}
      <div className="table-wrap">
        <table className="grid">
          <thead>
            <tr>
              {head("title", "Question")}
              {head("priority", "Priority")}
              {head("runs", "Times asked", true)}
              <th>From</th>
            </tr>
          </thead>
          <tbody>
            {items.map((i) => (
              <tr key={i.key}>
                <td>
                  <button type="button" className="item-title" onClick={() => p.onOpen(i.key, i.title, i.category || p.id, i.group)}>
                    {i.title}
                  </button>
                  {i.help && <div className="muted small">{i.help}</div>}
                </td>
                <td>
                  <select aria-label={`Priority of ${i.title}`} className={i.priority > 0 ? "high" : i.priority < 0 ? "low" : ""} value={i.priority} onChange={(e) => set(i, Number(e.target.value))}>
                    <option value={1}>High</option>
                    <option value={0}>Normal</option>
                    <option value={-1}>Low</option>
                  </select>
                </td>
                <td className="num">{i.runs ? count(i.runs) : ""}</td>
                <td className="nowrap muted">{i.own ? "yours" : FROM[i.group]}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
