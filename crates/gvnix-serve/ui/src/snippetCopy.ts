// Pure: the user's own copy of a snippet (tested by test/format.test.ts).

import type { Param, Snippet, SnippetInfo } from "./api";

const dflt = (p: Param) => (p.default === undefined || p.default === null ? "" : String(p.default));

/** The values in the form: typed, else the default. */
export function formValues(info: SnippetInfo, typed: Record<string, string>): Record<string, string> {
  return Object.fromEntries((info.snippet.params ?? []).map((p) => [p.name, typed[p.name] ?? dflt(p)]));
}

/** A slug for a snippet id from a name: lowercase letters, digits, '.', '-', '_'. */
export function slug(name: string): string {
  return (
    name
      .toLowerCase()
      .normalize("NFKD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/[^a-z0-9._-]+/g, "-")
      .replace(/^[-.]+|[-.]+$/g, "")
      .slice(0, 80) || "snippet"
  );
}

/** The snippet as the user's own: the typed values become its defaults; an edited command
 *  replaces its command. Another group's snippet gets the id `my.<id>` (or `my.<name>` when
 *  renamed). */
export function ownCopy(info: SnippetInfo, typed: Record<string, string>, command: string | undefined, title: string): Snippet {
  const s = info.snippet;
  const mine = info.group === "user";
  const params = (s.params ?? []).map((pa) => {
    const v = (typed[pa.name] ?? "").trim();
    if (v === "") return pa;
    const d = pa.type === "int" && /^-?\d+$/.test(v) ? Number(v) : v;
    return { ...pa, default: d };
  });
  const id = mine && title === s.title ? s.id : title === s.title ? `my.${s.id}` : `my.${slug(title).replace(/^my-/, "")}`;
  return { ...s, id: id.slice(0, 120), title, params, command: command ?? s.command };
}

export const suggestedName = (title: string) => `My ${title.charAt(0).toLowerCase()}${title.slice(1)}`;
