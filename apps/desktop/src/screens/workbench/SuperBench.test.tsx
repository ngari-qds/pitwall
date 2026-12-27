import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, expect, it, vi } from 'vitest';
import type { SimSettings } from '../../ipc';
import { setSimContext } from '../../lib/simContext';
import { SuperBench } from './SuperBench';

afterEach(() => vi.unstubAllGlobals());

it('only shows a saved BRAIN component count for the selection query that produced it', () => {
  const selection = 'own';
  const settings: SimSettings = {
    instrumentType: 'EQUITY', region: 'USA', universe: 'TOP3000', delay: 1,
    decay: 0, neutralization: 'MARKET', truncation: 0.08, pasteurization: 'ON',
    unitHandling: 'VERIFY', nanHandling: 'OFF', language: 'FASTEXPR', visualization: false,
  };
  const storage = new Map([
    ['pw.step.workbench.super', 'count'],
    ['pw.workbench.super.expansion', JSON.stringify({ selections: [{ expression: selection, ok: true }] })],
    ['pw.workbench.super.countEvidence', JSON.stringify({
      queryKey: JSON.stringify(['EQUITY', 'USA', 1, 'POSITIVE', 1000, [selection]]),
      checkedAt: '2026-12-23T00:00:00Z',
      counts: [{ selection, count: 25, message: '', usable: true }],
      kept: [selection],
    })],
  ]);
  vi.stubGlobal('window', { localStorage: {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
  } });

  setSimContext('SUPER', settings);
  const checked = renderToStaticMarkup(<SuperBench />);
  expect(checked).toContain('Count again');
  expect(checked).toContain('1 usable of 1');

  setSimContext('SUPER', { ...settings, delay: 0 });
  const changed = renderToStaticMarkup(<SuperBench />);
  expect(changed).toContain('Ask BRAIN (1)');
  expect(changed).not.toContain('1 usable of 1');
});
