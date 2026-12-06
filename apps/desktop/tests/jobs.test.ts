import { describe, expect, it } from 'vitest';
import type { Task } from '../src/ipc';
import { latestTask, openTask, sameJob } from '../src/lib/jobs';

const task = (id: string, state: Task['state'], params: unknown, updatedAt: number): Task => ({
  id,
  kind: 'sync.alphas',
  title: id,
  state,
  params,
  checkpoint: {},
  progress: { done: 0, total: null, message: '' },
  priority: 0,
  attempts: 0,
  leaseOwner: null,
  leaseUntil: null,
  waitReason: null,
  notBefore: 0,
  lastError: null,
  parentId: null,
  subjectId: null,
  createdAt: 0,
  updatedAt,
  startedAt: null,
  finishedAt: null,
});

// What the core stores: every field, defaults included.
const stored = (set: string, region: string | null = null) => ({
  job: 'alphas',
  full: false,
  scope: { instrumentType: null, region, delay: null, universe: null, status: null },
  set,
  filter: { createdFrom: null, createdBefore: null, kind: null, minSharpe: null, minFitness: null },
  skipPnl: false,
});

describe('sync buttons know their recorded task', () => {
  it('matches a job however many defaults are spelled out', () => {
    expect(sameJob(stored('submitted'), { job: 'alphas', full: false, scope: {}, set: 'submitted' })).toBe(true);
    expect(sameJob(stored('submitted'), { job: 'alphas', full: false, scope: {} })).toBe(true);
    expect(sameJob(stored('unsubmitted'), { job: 'alphas', full: false, scope: {}, set: 'submitted' })).toBe(false);
    expect(sameJob(stored('submitted', 'USA'), { job: 'alphas', full: false, scope: { region: 'USA' }, set: 'submitted' })).toBe(true);
    expect(sameJob(stored('submitted', 'USA'), { job: 'alphas', full: false, scope: {}, set: 'submitted' })).toBe(false);
    expect(sameJob({ ...stored('unsubmitted'), filter: { minSharpe: 1.25 } }, { job: 'alphas', full: false, scope: {}, set: 'unsubmitted', filter: { minSharpe: 1.25, kind: null } })).toBe(true);
  });

  it('finds the open task to show, and the latest one for its status line', () => {
    const tasks = [task('old', 'done', stored('submitted'), 1), task('now', 'running', stored('submitted'), 5), task('other', 'queued', stored('unsubmitted'), 9)];
    const job = { job: 'alphas' as const, full: false, scope: {}, set: 'submitted' as const };
    expect(openTask(tasks, job)?.id).toBe('now');
    expect(latestTask(tasks, job)?.id).toBe('now');
    expect(openTask([tasks[0]], job)).toBeUndefined();
    expect(latestTask([tasks[0]], job)?.id).toBe('old');
  });
});
