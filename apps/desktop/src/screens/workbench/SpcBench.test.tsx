import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it, vi } from 'vitest';
import type { SpcOverview } from '../../ipc';
import { SpcBench } from './SpcBench';

const seed = vi.hoisted(() => ({ overview: null as SpcOverview | null }));
vi.mock('react', async (importOriginal) => {
  const react = await importOriginal<typeof import('react')>();
  return {
    ...react,
    useState<T>(initial: T) {
      if (initial !== null || seed.overview === null) return react.useState(initial);
      // The first nullable state in SpcBench is the overview loaded from IPC.
      const overview = seed.overview;
      seed.overview = null;
      return react.useState(overview);
    },
  };
});

it('opens SPC drafts from both entry points with connected execution models', () => {
  const overview: SpcOverview = {
    prompts: [],
    coverage: { prompts: 0, active: 0, tested: 0, submitted: 0, instruments: 0, segments: [], mostShared: null, overLimit: [], today: 0, short: [] },
    crew: 'Test crew', regions: [], sectors: [], frequencies: [], models: [],
    canSearch: true, openfigiKey: false,
    executionModels: [{ provider: 'test', model: 'test-model', canSearch: true, isDefault: true }],
  };
  for (const competition of [false, true]) {
    seed.overview = overview;
    const page = renderToStaticMarkup(<SpcBench competition={competition} />);
    expect(page).toContain('Prompt drafts');
    expect(page).toContain('Build validation-first prompt');
  }
});
