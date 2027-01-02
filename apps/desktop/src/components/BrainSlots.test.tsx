import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { Concurrency } from '../ipc';
import { BrainSlots, brainSlotsTitle } from './BrainSlots';

const mixed: Concurrency = {
  accountLimit: 8, limit: 8, effective: 5, superLimit: 3, agnosticLimit: 2,
  globalSuperLimit: 1, regionalSuperWithGlobalLimit: 1,
  inFlight: 4, superInFlight: 2, globalSuperInFlight: 1, agnosticInFlight: 2,
  agentsTune: false, lanes: 1, observedUntil: 1000, batchSize: 10, noticeSharpe: 1.58,
};

it('uses the same account and scope counts in both displays', () => {
  const title = brainSlotsTitle(mixed);
  expect(title).toContain('4 in use · current queue cap 5 · shared BRAIN account cap 8');
  expect(title).toContain('Regular 2/8, including ALL 2/2');
  expect(title).toContain('SuperAlpha other regions 1/1 · GLB 1/1');

  for (const compact of [false, true]) {
    const html = renderToStaticMarkup(<BrainSlots concurrency={mixed} compact={compact} />);
    if (compact) {
      expect(html).not.toContain('BRAIN 4/5 in use');
      expect(html).not.toContain('title=');
      expect(html.match(/border-emerald-400/g)).toHaveLength(8);
      expect(html.match(/border-violet-400/g)).toHaveLength(3);
    } else {
      expect(html).toContain('BRAIN 4/5 in use');
    }
    expect(html).toContain('GLB 1/1');
    expect(html).not.toContain('<button');
  }
});

it('shows the regional cap and why GLB is waiting while two regional SuperAlphas run', () => {
  const title = brainSlotsTitle({ ...mixed, globalSuperInFlight: 0 });
  expect(title).toContain('SuperAlpha other regions 2/3 · GLB 0/1');
  expect(title).toContain('GLB waits until at most one other SuperAlpha is running');
});
