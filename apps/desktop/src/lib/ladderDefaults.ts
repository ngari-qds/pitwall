import type { LadderSpec } from '../ipc';

/**
 * The Operator Ladder's default spec. It lives here, not in LadderBench, so the plan editor can
 * read it without importing the Ladder screen — a locked build stubs that screen out of the
 * bundle, but a plan may still describe a ladder campaign.
 */
export const DEFAULT_LADDER: LadderSpec = {
  operators: 'all',
  only: [],
  windows: [],
  group: 'subindustry',
  topK: 3,
  maxRungs: 3,
  targetSharpe: 1.25,
  targetFitness: 1,
  sweepAfter: true,
  keepClimbing: false,
  fieldRule: { by: 'either', maxUsers: 0, maxAlphas: 0, minValueScore: null },
};
