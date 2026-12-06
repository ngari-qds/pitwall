import type { DataStrategy } from '../ipc';

/** How Pitwall chooses data fields, the same everywhere: campaigns, autopilots and the Template Studio. */
export const STRATEGIES: { value: DataStrategy; label: string; hint: string }[] = [
  { value: 'balanced', label: 'Balanced', hint: 'Covered fields, less crowded ones first' },
  { value: 'valueScore', label: 'Value score', hint: 'Datasets BRAIN scores highly for this scope' },
  { value: 'leastCrowded', label: 'Least crowded', hint: 'Fields few researchers and alphas use' },
  { value: 'coverage', label: 'Coverage', hint: 'The best-covered fields' },
  { value: 'pyramidMultiplier', label: 'Pyramid multiplier', hint: 'Pyramids that pay more because few alphas use them' },
  { value: 'uniform', label: 'Uniform', hint: 'Every usable field equally likely' },
  { value: 'untapped', label: 'Untapped', hint: 'Few researchers, good coverage, from the datasets your own record says hold up best' },
];
