// Saving a snippet as the user's own (from the form, or when a changed tab is closed).

import { api, ApiError, type Snippet } from "./api";
export { formValues, ownCopy, slug, suggestedName } from "./snippetCopy";

/** Saves; an existing snippet of that id is replaced only after asking (or when `replace`). */
export async function saveOwn(copy: Snippet, replace: boolean): Promise<string | null> {
  const post = (r: boolean) => api<{ key: string }>("POST", "/api/snippets", { snippet: copy, replace: r });
  try {
    return (await post(replace)).key;
  } catch (x) {
    if (x instanceof ApiError && x.status === 409) {
      if (!window.confirm(`You already have a snippet saved as “${copy.title}” (${copy.id}). Replace it?`)) return null;
      return (await post(true)).key;
    }
    throw x;
  }
}

