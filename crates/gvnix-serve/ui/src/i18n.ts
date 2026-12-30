// The page's texts by key. English for now; a language file has the same keys and {places}.

import en from "./lang/en.json" with { type: "json" };

export type Key = keyof typeof en;
const texts = en as Record<string, string>;
export const language = "en";

/** The text of a key, its {places} filled. */
export function t(key: Key, values: Record<string, string | number> = {}): string {
  return fill(texts[key], values);
}

/** The text of a key that is put together, or nothing. */
export const maybe = (key: string): string | undefined => (Object.hasOwn(texts, key) ? texts[key] : undefined);

export const fill = (text: string, values: Record<string, string | number>) =>
  text.replace(/\{(\w+)\}/g, (all, name: string) => (Object.hasOwn(values, name) ? String(values[name]) : all));

/** "a, b, and c" or "a, b, or c", as the language has it. */
export const list = (items: string[], type: "conjunction" | "disjunction") => new Intl.ListFormat(language, { type }).format(items);
export const plural = (n: number) => new Intl.PluralRules(language).select(n);
