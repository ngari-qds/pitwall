import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { SimulationProcess } from '../ipc';
import { processOnScreen } from './ScreenJobs';
import { SimulationJobActions, simulationJobStatus } from './SimulationJobActions';

const rung: SimulationProcess = {
  id: 'batch:one', experimentId: 'one', source: 'workbench', label: 'Ladder rung 2 · Wrap · 3 fields',
  processPaused: false, waiting: 10, running: 1, done: 3, failed: 0, cancelled: 0,
};

it('keeps saved Ladder batches on Ladder and leaves campaigns to Mission Control', () => {
  expect(processOnScreen(rung, 'ladder')).toBe(true);
  expect(processOnScreen(rung, 'alpha')).toBe(false);
  expect(processOnScreen({ ...rung, campaignId: 'campaign' }, 'ladder')).toBe(false);
  expect(processOnScreen({ ...rung, label: 'transfer abc → USA' }, 'data')).toBe(true);
});

it('offers pause and resume for the same batch, and hides run controls after stop even with requests in flight', () => {
  const onAction = async () => {};
  const paused = { ...rung, processPaused: true };
  const stopped = { ...paused, processStopped: true };
  expect(renderToStaticMarkup(<SimulationJobActions process={rung} busy={false} onAction={onAction} />)).toContain('Pause');
  expect(renderToStaticMarkup(<SimulationJobActions process={paused} busy={false} onAction={onAction} />)).toContain('Resume');
  expect(simulationJobStatus(stopped)).toBe('Stopped');
  expect(renderToStaticMarkup(<SimulationJobActions process={stopped} busy={false} onAction={onAction} />)).toBe('');
});
