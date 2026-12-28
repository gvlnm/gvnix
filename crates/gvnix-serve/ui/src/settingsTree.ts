// Pure: the settings as a tree, and the search in it (tested by test/settings.test.ts).

export type Kind =
  | { type: "int"; min: number; max: number; unit: string }
  | { type: "choice"; choices: [string, string][] }
  | { type: "bool" }
  | { type: "folders" };

export interface Setting {
  key: string;
  branch: string;
  title: string;
  doc: string;
  /** more words to find it by */
  words: string;
  kind: Kind;
  default: unknown;
  value: unknown;
  changed: boolean;
}

export interface Branch {
  id: string;
  title: string;
}

/** Every word of the search is somewhere in the setting: its name, what it does, its key, the
 *  other words for it, the name of its branch. */
export function matches(s: Pick<Setting, "key" | "title" | "doc" | "words">, branch: string, search: string): boolean {
  const text = `${s.key} ${s.title} ${s.doc} ${s.words} ${branch}`.toLowerCase();
  return search
    .toLowerCase()
    .split(/\s+/)
    .every((w) => text.includes(w));
}

/** The branches with what is found in them; empty ones are left out. */
export function found<T extends Setting>(branches: Branch[], settings: T[], search: string, onlyChanged: boolean): { branch: Branch; settings: T[] }[] {
  return branches
    .map((branch) => ({
      branch,
      settings: settings.filter((s) => s.branch === branch.id && (!onlyChanged || s.changed) && matches(s, branch.title, search)),
    }))
    .filter((b) => b.settings.length > 0);
}

/** What was typed, as the value to send; null when it is not one. */
export function typed(kind: Kind, text: string): unknown {
  if (kind.type === "folders") return text.split("\n").map((l) => l.trim()).filter(Boolean);
  if (kind.type === "int") {
    const n = /^\d+$/.test(text.trim()) ? Number(text) : NaN;
    return n >= kind.min && n <= kind.max ? n : null;
  }
  return text;
}

export const shown = (kind: Kind, v: unknown): string => (kind.type === "folders" ? (v as string[]).join("\n") : String(v));
