// The gvnix serve API (crates/gvnix-serve/src/server.rs). The key (token mode) or the session
// (password mode) lives in this browser tab only (sessionStorage) and goes out as a Bearer
// header: no cookies.

import { lineSplitter, type RunEvent } from "./ndjson";
import type { Field } from "./format";
import type { Theme } from "./theme";

const KEY = "gvnix.serve.token";

export const session = {
  get: () => sessionStorage.getItem(KEY),
  set: (t: string) => sessionStorage.setItem(KEY, t),
  clear: () => sessionStorage.removeItem(KEY),
};

/** The page was opened at its settings (the icon's menu, or after a change of the port). */
export let openAtSettings = false;

/** The token from `#token=…` in the address gvnix serve printed: kept, then taken out of
 *  the address bar (and the history) so it is not shared by copying the address. */
export function takeTokenFromAddress() {
  const m = /(?:^#|&)token=([0-9A-Za-z_-]+)/.exec(location.hash);
  openAtSettings = /[#&]settings$/.test(location.hash);
  if (m) session.set(m[1]);
  if (m || openAtSettings) history.replaceState(null, "", location.pathname + location.search);
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

export const SIGNED_OUT = "gvnix-signed-out";

function signedOut() {
  session.clear();
  window.dispatchEvent(new Event(SIGNED_OUT));
}

const REPEATABLE = (method: string, path: string) =>
  method === "GET" || path === "/api/run" || path === "/api/check" || path.startsWith("/api/filter/") || path === "/api/tabs";

async function call(method: string, path: string, body?: unknown, signal?: AbortSignal, keepalive?: boolean): Promise<Response> {
  const t = session.get();
  const send = () =>
    fetch(path, {
      method,
      signal,
      keepalive,
      headers: {
        ...(t ? { authorization: `Bearer ${t}` } : {}),
        ...(body === undefined ? {} : { "content-type": "application/json" }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  let r: Response;
  try {
    // A browser that has just started, or whose network changed, can drop the requests under way.
    // Those that change nothing are sent once more. The others are not: the first may have
    // arrived, and a second delete would say that the files are not there.
    r = await send().catch(async (e) => {
      if ((e as Error).name === "AbortError" || !REPEATABLE(method, path)) throw e;
      await new Promise((f) => setTimeout(f, 300));
      return send();
    });
  } catch (e) {
    if ((e as Error).name === "AbortError") throw e;
    throw new ApiError(0, "The playground server does not answer. Is `gvnix serve` still running?");
  }
  if (r.status === 401 && path !== "/api/login") signedOut();
  return r;
}

async function errorOf(r: Response): Promise<ApiError> {
  let msg = r.statusText || `error ${r.status}`;
  try {
    const d = await r.json();
    if (d && typeof d.error === "string") msg = d.error;
  } catch {
    /* not JSON */
  }
  return new ApiError(r.status, msg);
}

/** `keepalive`: it is sent even when the page closes. */
export async function api<T>(method: string, path: string, body?: unknown, keepalive?: boolean): Promise<T> {
  const r = await call(method, path, body, undefined, keepalive);
  if (!r.ok) throw await errorOf(r);
  const text = await r.text();
  return (text ? JSON.parse(text) : null) as T;
}

export const get = <T,>(p: string) => api<T>("GET", p);

// ---- shapes ----

export interface Info {
  mode: "token" | "password";
}
export interface WhoAmI {
  user: string | null;
  host: string;
  home: string | null;
  version: string;
  /** null: never chosen */
  theme: Theme | null;
  /** another program has the port */
  port_notice: string | null;
  /** nothing can be kept, and why */
  problem: string | null;
}
export interface TreeItem {
  key: string;
  title: string;
  applet: string;
  group: "system" | "user" | "public";
  category?: string;
  help?: string;
  own?: boolean;
  /** how often it was asked */
  runs: number;
  /** 1: high, -1: low */
  priority: number;
}
export interface TreeCategory {
  id: string;
  title: string;
  items: TreeItem[];
}
export interface TreeGroup {
  id: "frequent" | "system" | "user" | "public";
  title: string;
  categories: TreeCategory[];
  verified_by?: string | null;
}
export interface Tree {
  groups: TreeGroup[];
  problems: string[];
}
export type ParamType = "path" | "text" | "pattern" | "int" | "size" | "duration" | "choice" | "snapshot" | "index";
export interface Param {
  name: string;
  label: string;
  type: ParamType;
  default?: string | number | null;
  required?: boolean;
  min?: number;
  max?: number;
  choices?: string[];
  help?: string;
}
export interface Snippet {
  version: number;
  id: string;
  title: string;
  category: string;
  help?: string;
  /** one command line, sh quoting (the snippet file's `command:`) */
  command: string;
  /** the applets whose examples and fields the page offers (never empty from the server) */
  help_for?: string[];
  params: Param[] | null;
  output: "rows" | "text";
}
export interface Describe {
  applet?: string;
  schema?: { id?: string; fields: Field[] };
}
export interface SnippetInfo {
  key: string;
  group: "system" | "user" | "public";
  /** saved on the page, which can change it */
  own: boolean;
  /** of another "user" snippet, the file it is in */
  file: string | null;
  snippet: Snippet;
  /** the command split into words by the server */
  argv: string[];
  fields: Describe | null;
}

export const snippetUrl = (key: string) => `/api/snippet?key=${encodeURIComponent(key)}`;

/** Besides the command: keep its rows as a snapshot, or show what changed since one. */
export interface SnapshotOptions {
  save?: string;
  replace?: boolean;
  compare?: string;
}
export type RunBody = (
  | { key: string; values: Record<string, string> }
  | { snippet: Snippet; values: Record<string, string> }
  | { argv: string[]; output: "rows" | "text" }
  /** a snapshot's rows, or the changes from `older` to it */
  | { stored: string; older?: string }
  /** make or update a file index */
  | { index: { folder: string; name: string; description: string; replace: boolean } }
) &
  SnapshotOptions;

export interface Examples {
  applet: string;
  text: string;
}
export const examplesUrl = (applet: string) => `/api/examples?applet=${encodeURIComponent(applet)}`;
export const describeUrl = (applet: string) => `/api/describe?applet=${encodeURIComponent(applet)}`;

const pause = (ms: number, signal: AbortSignal) =>
  new Promise<void>((done, stop) => {
    const end = () => {
      clearTimeout(t);
      stop(new DOMException("stopped", "AbortError"));
    };
    if (signal.aborted) return stop(new DOMException("stopped", "AbortError"));
    const t = setTimeout(() => {
      signal.removeEventListener("abort", end);
      done();
    }, ms);
    signal.addEventListener("abort", end, { once: true });
  });

/** Runs a command and calls `on` for every event as it arrives. Rejects with ApiError for an
 *  answer that is not a stream (a bad value, an unknown applet), with AbortError on cancel. */
export async function runStream(body: RunBody, signal: AbortSignal, on: (e: RunEvent) => void): Promise<void> {
  let r = await call("POST", "/api/run", body, signal);
  // no place is free: ask again until there is one. A waiting request would use up one of the
  // few connections that the browser has for all tabs of the page.
  while (r.status === 202) {
    const { queued } = (await r.json()) as { queued: { ticket: string; before: number } };
    on({ type: "queued", ...queued });
    await pause(700, signal);
    r = await call("POST", "/api/run", { ...body, ticket: queued.ticket }, signal);
  }
  if (!r.ok) throw await errorOf(r);
  if (!r.body) throw new ApiError(0, "the server sent no result");
  const reader = r.body.getReader();
  const dec = new TextDecoder();
  const split = lineSplitter();
  const emit = (lines: string[]) => {
    for (const l of lines) {
      try {
        on(JSON.parse(l) as RunEvent);
      } catch {
        /* a broken line: skip it */
      }
    }
  };
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    emit(split.push(dec.decode(value, { stream: true })));
  }
  emit(split.push(dec.decode()));
  emit(split.end());
}
