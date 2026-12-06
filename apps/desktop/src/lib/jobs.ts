import type { SyncJob, Task } from '../ipc';

/** Drops what does not change a job's meaning (nulls, false, empty lists and objects), recursively. */
function trim(v: unknown): unknown {
  if (Array.isArray(v)) return v.length ? v.map(trim) : undefined;
  if (v && typeof v === 'object') {
    const out: Record<string, unknown> = {};
    for (const k of Object.keys(v).sort()) {
      const t = trim((v as Record<string, unknown>)[k]);
      if (t !== undefined) out[k] = t;
    }
    return Object.keys(out).length ? out : undefined;
  }
  if (v === null || v === false || v === '') return undefined;
  return v;
}

/** Whether a task's parameters are this job (the core stores every field; the screen may leave defaults out). */
export function sameJob(params: unknown, job: SyncJob): boolean {
  const withDefaults = job.job === 'alphas' ? { set: 'submitted', ...job } : job;
  const p = params && typeof params === 'object' && (params as { job?: string }).job === 'alphas' ? { set: 'submitted', ...(params as object) } : params;
  return JSON.stringify(trim(p)) === JSON.stringify(trim(withDefaults));
}

export const OPEN_STATES = ['queued', 'running', 'waiting', 'paused'] as const;

/** The most recent task recorded for this job, if any. */
export function latestTask(tasks: Task[], job: SyncJob): Task | undefined {
  return tasks.filter((t) => sameJob(t.params, job)).sort((a, b) => b.updatedAt - a.updatedAt)[0];
}

/** An unfinished task for this job: clicking its button again shows it instead of queuing a twin. */
export function openTask(tasks: Task[], job: SyncJob): Task | undefined {
  return tasks.find((t) => (OPEN_STATES as readonly string[]).includes(t.state) && sameJob(t.params, job));
}
