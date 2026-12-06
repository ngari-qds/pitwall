// Matching for the command palette.

/** How well `query` matches `text`: every word must appear (a prefix of a word scores best). */
export function score(query: string, text: string): number {
  const t = text.toLowerCase();
  let total = 0;
  for (const w of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    const i = t.indexOf(w);
    if (i < 0) return 0;
    total += i === 0 ? 3 : /\W/.test(t[i - 1] ?? ' ') ? 2 : 1;
  }
  return total;
}

/** Looks like a BRAIN alpha id: six to eight letters and digits, with at least one of each. */
export const looksLikeAlphaId = (q: string) => /^[A-Za-z0-9]{6,8}$/.test(q) && /\d/.test(q) && /[A-Za-z]/.test(q);
