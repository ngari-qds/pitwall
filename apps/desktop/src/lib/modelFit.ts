/**
 * What a model's name says about how it suits a button (answers wanted in seconds), read as Pitwall
 * reads it when it picks one (`crates/pw-ai/src/models.rs`): too small to follow the task (under 7B
 * parameters, an effective size like `e4b` included), or a reasoning model that thinks for a
 * minute before every answer. `null` when nothing in the name says either.
 */
export function modelCaveat(id: string): string | null {
  const name = (id.toLowerCase().split('/').pop() ?? id).trim();
  const words = name.split(/[-_:. ]/);
  let size: number | null = null;
  for (const w of words) {
    const m = /^e?(\d+(?:\.\d+)?)([bt])$/.exec(w);
    if (!m) continue;
    const n = Number(m[1]) * (m[2] === 't' ? 1000 : 1);
    size = size == null ? n : Math.max(size, n);
  }
  if (size != null && size < 7) return `about ${size}B parameters: often too small to write what Pitwall asks (it may answer with nothing)`;
  if (words.some((w) => ['reasoning', 'reasoner', 'thinking', 'think', 'r1', 'qwq'].includes(w))) return 'a reasoning model: it thinks before every answer, so a button can wait a minute or more';
  return null;
}
