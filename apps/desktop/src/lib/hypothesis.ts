// The research ledger's vocabulary for the screens: an empty pre-registration, what sealing needs,
// how each status reads, and a way for other screens to open a hypothesis or simulate under one.

import type { HypothesisDraft, HypothesisStatus } from '../ipc/types';

export const EMPTY_DRAFT: HypothesisDraft = {
  title: '',
  idea: '',
  mechanism: '',
  counterparty: '',
  dataRationale: '',
  expectedSign: null,
  horizonClass: null,
  expectedTurnoverBand: null,
  scope: [],
  killCriteria: '',
  budgetSims: null,
  testPeriod: null,
};

/** What must be written before sealing; the same list as the store's. */
export function missingForSeal(d: HypothesisDraft): string[] {
  const m: string[] = [];
  if (!d.title.trim()) m.push('title');
  if (!d.mechanism.trim()) m.push('mechanism');
  if (!d.killCriteria.trim()) m.push('kill criteria');
  if (d.budgetSims == null) m.push('simulation budget');
  if (d.expectedSign == null) m.push('expected sign');
  return m;
}

export const STATUS_TONE: Record<HypothesisStatus, 'neutral' | 'accent' | 'gold' | 'danger' | 'success'> = {
  draft: 'neutral',
  active: 'accent',
  parked: 'gold',
  killed: 'danger',
  graduated: 'success',
};

/** How a recorded decision reads. */
export const DECISION_LABEL: Record<string, string> = {
  seal: 'Sealed',
  unseal: 'Looked at the held-out period',
  activate: 'Reactivated',
  park: 'Parked',
  kill: 'Killed',
  graduate: 'Graduated',
  pick_variant: 'Picked a variant',
};

/** Whether a hypothesis still takes new trials. */
export const takesTrials = (s: HypothesisStatus) => s === 'draft' || s === 'active';

export const KEYS = {
  selected: 'research.selected',
  workbench: 'workbench.hypothesis',
} as const;

/** The list entry that shows trials run without a hypothesis. */
export const UNFILED = '@unfiled';

function put(key: string, value: unknown) {
  try {
    window.localStorage.setItem(`pw.${key}`, JSON.stringify(value));
  } catch {
    // Storage blocked: the screen opens with what it had.
  }
}

/** Opens a hypothesis (or the unfiled trials) on the Research screen. */
export function openInResearch(id: string) {
  put(KEYS.selected, id);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'research' }));
  window.dispatchEvent(new CustomEvent('pw:research-selected'));
}

/** Makes the Workbench simulate under this hypothesis, and opens it. */
export function simulateUnder(id: string) {
  put(KEYS.workbench, id);
  window.dispatchEvent(new CustomEvent('pw:workbench-hypothesis'));
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
}
