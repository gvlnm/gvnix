// Pure: the name offered for a file index of a folder (tested by test/indexes.test.ts).

export interface FileIndex {
  name: string;
  folder: string;
  description: string;
  /** nanoseconds since 1970 */
  created: number;
  rows: number;
  bytes: number;
  /** named by its owner; the weekly ones are updatedb's own */
  own: boolean;
}

/** `~/sites/blog` is `sites-blog`, `C:\` is `drive-c`, `/` is `whole-computer`. */
export function indexName(folder: string, home: string | null): string {
  const slashes = (s: string) => s.trim().replace(/\\/g, "/").replace(/\/+$/, "");
  const typed = folder.trim();
  if (typed === "") return "";
  let f = slashes(typed);
  const h = home ? slashes(home) : null;
  if (f === "") return "whole-computer";
  if (f === "~" || f === h) return "home";
  if (f.startsWith("~/")) f = f.slice(2);
  else if (h && f.startsWith(h + "/")) f = f.slice(h.length + 1);
  const drive = /^([A-Za-z]):$/.exec(f);
  if (drive) return `drive-${drive[1].toLowerCase()}`;
  const n = f
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^A-Za-z0-9._-]+/g, "-")
    .replace(/^[-.]+|-+$/g, "")
    .slice(0, 100);
  return n || "folder";
}
