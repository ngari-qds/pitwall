/** The canonical window grid: neighbouring values test for a plateau, not a knife edge. */
export const WINDOWS = [5, 10, 21, 42, 63, 126, 252];

/**
 * Plateau variants of an expression: each integer literal that sits on the window grid moved to its
 * neighbours, one at a time. Comments are left alone. At most `limit` variants, original excluded.
 */
export function windowVariants(expression: string, limit = 6): string[] {
  const out: string[] = [];
  const re = /\b\d+\b/g;
  const code = expression.replace(/\/\*[\s\S]*?\*\//g, (m) => ' '.repeat(m.length));
  let m: RegExpExecArray | null;
  while ((m = re.exec(code)) && out.length < limit) {
    const n = Number(m[0]);
    const i = WINDOWS.indexOf(n);
    if (i < 0) continue;
    for (const j of [i - 1, i + 1]) {
      if (j < 0 || j >= WINDOWS.length || out.length >= limit) continue;
      const v = expression.slice(0, m.index) + String(WINDOWS[j]) + expression.slice(m.index + m[0].length);
      if (!out.includes(v)) out.push(v);
    }
  }
  return out;
}
