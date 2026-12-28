// The earlier versions of one's own snippet, and snippets as files: out, to share them, and in.

import { useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, ApiError, get } from "./api";
import { saveFile } from "./exports";
import { humanTime } from "./format";
import { Dialog } from "./Dialog";

interface Version {
  version: number;
  /** seconds since 1970 */
  saved: number;
  title: string;
  command: string;
}

export function VersionsDialog({ snippet, onClose, onRestored }: { snippet: string; onClose: () => void; onRestored: () => void }) {
  const q = useQuery({ queryKey: ["versions", snippet], queryFn: () => get<{ versions: Version[] }>(`/api/snippets/versions?key=${encodeURIComponent(snippet)}`), staleTime: 0 });
  const [error, setError] = useState<string | null>(null);
  const list = q.data?.versions ?? [];
  const back = async (version: number) => {
    try {
      await api("POST", "/api/snippets/restore", { key: snippet, version });
      onRestored();
    } catch (x) {
      setError((x as Error).message);
    }
  };
  return (
    <Dialog title="Versions of this snippet" onClose={onClose} wide>
      {q.isPending && <p className="muted">Loading…</p>}
      {(q.isError || error) && <p className="error">{error ?? (q.error as Error).message}</p>}
      <table className="grid versions">
        <thead>
          <tr>
            <th>Saved</th>
            <th>Name</th>
            <th>Command</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {list.map((v, i) => (
            <tr key={v.version}>
              <td className="nowrap">{humanTime(v.saved * 1e9)}</td>
              <td>{v.title}</td>
              <td className="mono">{v.command}</td>
              <td className="row-actions">
                {i === 0 ? (
                  <span className="muted small">now</span>
                ) : (
                  <button type="button" className="link-btn small" onClick={() => back(v.version)}>
                    Use this one
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}

/** The snippet as a `.snippet.yml` file, for others or for a folder in git. */
export async function saveAsFile(key: string) {
  const r = await get<{ text: string; name: string }>(`/api/snippets/text?key=${encodeURIComponent(key)}`);
  saveFile(r.name, "application/yaml", r.text);
}

export function ImportSnippet() {
  const qc = useQueryClient();
  const input = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<string | null>(null);
  const add = async (files: File[]) => {
    setError(null);
    for (const f of files) {
      const text = await f.text();
      const post = (replace: boolean) => api("POST", "/api/snippets/import", { text, replace });
      try {
        await post(false);
      } catch (x) {
        try {
          if (!(x instanceof ApiError && x.status === 409)) throw x;
          if (window.confirm(`You already have the snippet in ${f.name}. Replace it? Its versions are kept.`)) await post(true);
        } catch (y) {
          setError(`${f.name}: ${(y as Error).message}`);
        }
      }
    }
    await Promise.all(["tree", "snippet"].map((k) => qc.invalidateQueries({ queryKey: [k] })));
  };
  return (
    <>
      <button type="button" className="link-btn small import" onClick={() => input.current?.click()} title="Add a .snippet.yml file that somebody gave you">
        Import…
      </button>
      <input
        ref={input}
        type="file"
        accept=".yml,.yaml"
        multiple
        hidden
        onChange={(e) => {
          const f = [...(e.target.files ?? [])];
          e.target.value = "";
          add(f);
        }}
      />
      {error && <p className="error small pad">{error}</p>}
    </>
  );
}
