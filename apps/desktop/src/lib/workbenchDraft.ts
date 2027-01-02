import type { SimSettings } from '../ipc';
import { mergeSimContext } from './simContext';
import { remember } from './kept';

// What the Workbench is editing, kept between visits and restarts, and a way for other screens to
// open something in it (an alpha's code, a SuperAlpha's parts, a template's instance).

export type WorkbenchMode = 'alpha' | 'python' | 'super' | 'templates' | 'invent' | 'decorrelate' | 'spc' | 'spc-research' | 'ladder' | 'harvest' | 'china-lab';

export const DRAFT_KEYS = {
  mode: 'workbench.mode',
  source: 'workbench.alpha.source',
  selection: 'workbench.super.selection',
  combo: 'workbench.super.combo',
} as const;

export function openBench(mode: WorkbenchMode) {
  remember(DRAFT_KEYS.mode, mode);
  window.dispatchEvent(new Event('pw:workbench-draft'));
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
}

let chinaLabTarget: string | undefined;

export function openChinaLab(alphaId: string) {
  chinaLabTarget = alphaId;
  remember(DRAFT_KEYS.mode, 'china-lab');
  window.dispatchEvent(new Event('pw:china-lab-target'));
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
}

export function takeChinaLabTarget() {
  const id = chinaLabTarget;
  chinaLabTarget = undefined;
  return id;
}

function put(key: string, value: unknown) {
  try {
    window.localStorage.setItem(`pw.${key}`, JSON.stringify(value));
  } catch {
    // Storage blocked: the Workbench opens with what it had.
  }
}

/**
 * Puts a regular alpha's expression, or a SuperAlpha's parts, in the Workbench before it opens.
 * `settings` (an alpha's own region, delay, universe, neutralization) become the simulation
 * context, so it is simulated where it lives, not in the account's first region.
 */
export function sendToWorkbench(draft: ({ expression: string } | { selection: string; combo: string }) & { settings?: Partial<SimSettings> }) {
  if (draft.settings) {
    const clean = Object.fromEntries(Object.entries(draft.settings).filter(([, v]) => v !== null && v !== undefined && v !== ''));
    if (Object.keys(clean).length) mergeSimContext('expression' in draft ? 'REGULAR' : 'SUPER', clean as Partial<SimSettings>);
  }
  if ('expression' in draft) {
    put(DRAFT_KEYS.source, draft.expression);
    put(DRAFT_KEYS.mode, 'alpha');
  } else {
    put(DRAFT_KEYS.selection, draft.selection);
    put(DRAFT_KEYS.combo, draft.combo);
    put(DRAFT_KEYS.mode, 'super');
  }
  window.dispatchEvent(new CustomEvent('pw:workbench-draft'));
}

/** Opens fields in the Workbench's Operator Ladder, in their scope, ready for rung 0. */
export function sendToLadder(fields: string[], settings?: Partial<SimSettings>) {
  if (settings) mergeSimContext('REGULAR', settings);
  put('workbench.ladder.fields', fields);
  put('workbench.ladder.rung', null);
  put(DRAFT_KEYS.mode, 'ladder');
  window.dispatchEvent(new CustomEvent('pw:workbench-draft'));
}

/** Opens a Python alpha in the Workbench's Python bench, with the lookback it needs. */
export function sendToPythonBench(code: string, lookback?: number) {
  put('workbench.python.source', code);
  if (lookback) put('workbench.python.lookback', lookback);
  put(DRAFT_KEYS.mode, 'python');
  try {
    window.localStorage.setItem('pw.step.workbench.python', 'edit');
  } catch {
    // It opens on the first step instead.
  }
  window.dispatchEvent(new CustomEvent('pw:workbench-draft'));
}

/** Opens an alpha in the Workbench's Decorrelate bench, to lower its correlation, turnover or drawdown. */
export function sendToDecorrelate(alphaId: string, goal: 'correlation' | 'turnover' | 'drawdown' = 'correlation') {
  // Through `remember`, so a bench already open switches to it at once.
  remember('workbench.decorrelate.alpha', alphaId);
  remember('workbench.decorrelate.goal', goal);
  remember('workbench.decorrelate.tab', 'variants');
  put(DRAFT_KEYS.mode, 'decorrelate');
  window.dispatchEvent(new CustomEvent('pw:workbench-draft'));
}

/** The same, from any screen: the Workbench opens on it. */
export function reworkAlpha(alphaId: string, goal: 'correlation' | 'turnover' | 'drawdown') {
  sendToDecorrelate(alphaId, goal);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
}

/** Turnover from which a result's alpha is offered a rerun wrapped by what makes it trade less. */
export const HIGH_TURNOVER = 0.3;
