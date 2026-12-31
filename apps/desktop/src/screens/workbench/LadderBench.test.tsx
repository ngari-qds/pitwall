import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, expect, it, vi } from 'vitest';
import type { TrialJudged } from '../../ipc';
import { LadderBench } from './LadderBench';

function result(trialId: string, overrides: Partial<TrialJudged> = {}): TrialJudged {
  return {
    trialId,
    state: 'done',
    expression: trialId,
    alphaId: null,
    sharpe: 1,
    fitness: 1,
    turnover: null,
    passes: false,
    unreliable: null,
    fails: [],
    repair: null,
    rank: null,
    meetsTarget: false,
    reversed: false,
    signedExpression: null,
    ...overrides,
  };
}

function renderSavedResults(results: TrialJudged[], parents: string[] = []) {
  const storage = new Map([
    ['pw.workbench.ladder.tab', JSON.stringify('results')],
    ['pw.workbench.ladder.judged', JSON.stringify(results)],
    ['pw.workbench.ladder.spec', JSON.stringify({ topK: 1 })],
    ['pw.workbench.ladder.parents', JSON.stringify(parents)],
  ]);
  vi.stubGlobal('window', { localStorage: { getItem: (key: string) => storage.get(key) ?? null } });
  return renderToStaticMarkup(<LadderBench />);
}

afterEach(() => vi.unstubAllGlobals());

it('wraps the marked results even when they fall outside the automatic top K', () => {
  const html = renderSavedResults([
    result('automatic', { sharpe: 3 }),
    result('manual-a', { sharpe: 2 }),
    result('manual-b', { sharpe: -1.5, reversed: true, signedExpression: '-manual-b' }),
    result('untrusted', { sharpe: 9, unreliable: 'Flat recent PnL' }),
  ], ['manual-b', 'untrusted', 'manual-a']);

  expect(html).toContain('Wrap selected 2');
  expect(html).toContain('Use ranked results');
  expect(html.match(/<ol[^>]*>(.*?)<\/ol>/)?.[1]).toBe('<li><code class="break-all">manual-a</code></li><li><code class="break-all">-manual-b</code></li>');
});

it('ranks trusted alphas by absolute Sharpe and marks the first row for Wrap the best 1', () => {
  const html = renderSavedResults([
    result('negative', { sharpe: -3, fitness: -1.2, rank: 3, reversed: true, signedExpression: '-negative' }),
    result('fitness-winner', { sharpe: 1.5, fitness: 4, rank: 1 }),
    result('untrusted', { sharpe: 9, unreliable: 'Flat recent PnL' }),
    result('pending', { sharpe: 7, state: 'simulating' }),
    result('sharpe-winner', { sharpe: 2.5, rank: 2 }),
    result('sharpe-tie', { sharpe: 2.5, fitness: 0.5 }),
    result('no-sharpe', { sharpe: null }),
  ]);
  const table = html.match(/<tbody>(.*?)<\/tbody>/)?.[1] ?? '';
  const rows = [...table.matchAll(/<tr[^>]*><td[^>]*>(\d+)<\/td><td[^>]*>([^<]+)<\/td>/g)];

  expect(rows.map(([, number, expression]) => [number, expression])).toEqual([
    ['1', 'negative'],
    ['2', 'sharpe-winner'],
    ['3', 'sharpe-tie'],
    ['4', 'fitness-winner'],
  ]);
  expect(table.match(/<tr\b/g)).toHaveLength(4);
  expect(rows.filter(([row]) => row.includes('bg-accent/5')).map(([, number]) => number)).toEqual(['1']);
  expect(table).toContain('title="As simulated: -3.00">3.00');
  expect(table).toContain('title="As simulated: -1.20">1.20');
});

it('shows an empty state when all judged results are untrusted', () => {
  const html = renderSavedResults([result('untrusted', { unreliable: 'Flat recent PnL' })]);

  expect(html).toContain('No trusted results with a Sharpe for this rung.');
  expect(html).not.toContain('<table');
});

it('prefers higher fitness within a tenth of the Sharpe leader', () => {
  const html = renderSavedResults([
    result('sharpe-leader', { sharpe: 2.40, fitness: 1.10 }),
    result('closer-fitter', { sharpe: -2.32, fitness: -1.40, turnover: 0.3, reversed: true, signedExpression: '-closer-fitter' }),
    result('lower-turnover', { sharpe: 2.31, fitness: 1.40, turnover: 0.12 }),
    result('outside-band', { sharpe: 2.22, fitness: 1.90 }),
  ]);
  const table = html.match(/<tbody>(.*?)<\/tbody>/)?.[1] ?? '';
  expect([...table.matchAll(/<tr[^>]*><td[^>]*>(\d+)<\/td><td[^>]*>([^<]+)<\/td>/g)].map(([, rank, label]) => [rank, label]))
    .toEqual([['1', 'lower-turnover'], ['2', 'closer-fitter'], ['3', 'sharpe-leader'], ['4', 'outside-band']]);
});
