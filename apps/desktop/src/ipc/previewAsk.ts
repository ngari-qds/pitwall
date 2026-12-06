// Browser preview of "Ask your records": the preview's hypotheses plus a few made-up lessons,
// journal entries and crew messages, matched word by word. With AI, a canned answer cites the
// first match. The app searches your real records with SQLite's full-text index.

import type { Api, HypothesisCard, RecallHit, RecordAnswer } from './types';

const DAY = 86_400_000;
const EXTRA: Omit<RecallHit, 'snippet'>[] = [
  { kind: 'lesson', ref: 'L1', at: Date.now() - 9 * DAY, title: 'Short-window volume signals fade after costs in EUR', text: 'verified · librarian' },
  { kind: 'journal', ref: 'M-12', at: Date.now() - 3 * DAY, title: 'wave · rules', text: 'Wave 4: 12 candidates, 3 passed the local gates; turnover rejected 5 (above 0.7).' },
  { kind: 'crew', ref: 'campaign:K-7', at: Date.now() - 2 * DAY, title: 'scrutineer to engineer · critique', text: 'Two proposals reuse the same analyst field with different windows: one idea counted twice.' },
  { kind: 'mission', ref: 'M-12', at: Date.now() - 4 * DAY, title: 'USA analyst revisions, single dataset', text: 'completed · Analyst revisions lead price' },
  { kind: 'alpha', ref: 'PRV00012', at: Date.now() - 6 * DAY, title: 'PRV00012 · USA D1 TOP3000 · ACTIVE', text: 'rank(ts_mean(close, 20)) pitwall_prv Sharpe 1.70 fitness 1.36 turnover 15.0% returns 7.0%' },
  { kind: 'trial', ref: 'PRV00031', at: Date.now() - 1 * DAY, title: 'Simulation · USA D1 TOP3000 · done', text: '-rank(ts_delta(volume, 10)) INDUSTRY decay 4 Sharpe 1.10 fitness 0.88 turnover 18.0% PRV00031' },
  { kind: 'template', ref: 'sd-ratio', at: Date.now() - 20 * DAY, title: 'Ratio within a dataset', text: 'rank({f1} / {f2}) Two related accounting values as a ratio.' },
];
const SKIP = new Set(['the', 'a', 'an', 'and', 'or', 'of', 'to', 'in', 'on', 'for', 'with', 'what', 'which', 'who', 'how', 'why', 'when', 'did', 'does', 'do', 'is', 'are', 'was', 'my']);

function words(q: string) {
  return q
    .toLowerCase()
    .split(/[^a-z0-9_]+/)
    .filter((w) => w.length > 1 && !SKIP.has(w));
}

function snippet(text: string, ws: string[]) {
  let out = text;
  for (const w of ws) out = out.replace(new RegExp(`\\b(${w}\\w*)`, 'i'), '[$1]');
  return out.length > 180 ? `${out.slice(0, 177)}…` : out;
}

export function previewAsk(gate: () => void, hypotheses: () => Promise<HypothesisCard[]>): Pick<Api, 'askRecords'> {
  return {
    async askRecords(question, ai): Promise<RecordAnswer> {
      gate();
      const ws = words(question);
      const pool: Omit<RecallHit, 'snippet'>[] = [
        ...(await hypotheses()).map((c) => ({
          kind: 'hypothesis' as const,
          ref: c.hypothesis.id,
          at: c.hypothesis.updatedAt,
          title: c.hypothesis.title,
          text: [c.hypothesis.idea, c.hypothesis.mechanism, c.hypothesis.counterparty, c.hypothesis.status].filter(Boolean).join(' '),
        })),
        ...EXTRA,
      ];
      const scored = pool
        .map((h) => {
          const hay = `${h.title} ${h.text}`.toLowerCase();
          const n = ws.filter((w) => hay.includes(w)).length;
          return { h, n: n + (ws.some((w) => h.title.toLowerCase().includes(w)) ? 0.5 : 0) };
        })
        .filter((x) => x.n >= 1)
        .sort((a, b) => b.n - a.n);
      const hits = scored.map(({ h }) => ({ ...h, snippet: snippet(h.text || h.title, ws) }));
      const first = hits[0];
      return {
        question,
        hits,
        answer: ai && first ? `The closest record is “${first.title}” [1]${hits[1] ? `, with “${hits[1].title}” [2] related` : ''}. In the app the crew writes this from your records, citing each source.` : null,
        by: ai && first ? 'preview' : 'search',
      };
    },
  };
}
