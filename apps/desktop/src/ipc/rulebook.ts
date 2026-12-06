import type { Rulebook, RulebookView } from './types';

/**
 * The rulebook as the core sends it. Its lists keep the names of the TOML file (`[[threshold]]`,
 * `[[rule]]`, `[[prior]]`, `[[setting]]`, `[[note]]`) so an export reads back unchanged; the
 * screens read them under plural names. Either spelling is accepted, and a missing list is empty.
 */
export function bookFromWire(raw: unknown): Rulebook {
  const b = (raw ?? {}) as Record<string, unknown>;
  const list = <T,>(plural: string, singular: string): T[] => {
    const v = b[plural] ?? b[singular];
    return Array.isArray(v) ? (v as T[]) : [];
  };
  return {
    version: typeof b.version === 'string' ? b.version : '?',
    thresholds: list<Rulebook['thresholds'][number]>('thresholds', 'threshold').map((t) => ({ ...t, regions: Array.isArray(t.regions) ? t.regions : [] })),
    rules: list<Rulebook['rules'][number]>('rules', 'rule').map((r) => ({ ...r, regions: Array.isArray(r.regions) ? r.regions : [] })),
    priors: list<Rulebook['priors'][number]>('priors', 'prior').map((p) => ({ ...p, neutralization: Array.isArray(p.neutralization) ? p.neutralization : [] })),
    settings: list<Rulebook['settings'][number]>('settings', 'setting'),
    notes: list<Rulebook['notes'][number]>('notes', 'note').map((n) => ({ ...n, regions: Array.isArray(n.regions) ? n.regions : [] })),
    ladder: b.ladder ? { ...(b.ladder as NonNullable<Rulebook['ladder']>), pass: Array.isArray((b.ladder as { pass?: unknown }).pass) ? (b.ladder as NonNullable<Rulebook['ladder']>).pass : [] } : null,
  };
}

/** A rulebook view from the core, with its book in the screens' shape. */
export function viewFromWire(raw: unknown): RulebookView {
  const v = (raw ?? {}) as Partial<RulebookView> & { book?: unknown };
  return {
    book: bookFromWire(v.book),
    edits: Array.isArray(v.edits) ? v.edits : [],
    skipped: Array.isArray(v.skipped) ? v.skipped : [],
    stale: Array.isArray(v.stale) ? v.stale : [],
  };
}
