import { useEffect, useRef } from 'react';
import { Badge, Button, Card, Progress, SectionHeading, cn } from '@pitwall/ui';
import { Pause, Play, RotateCcw, Square, Trash2 } from 'lucide-react';
import type { Task, TaskAction } from '../../ipc';
import { titleCaseJob } from '../queue/JobResults';
import { StatusBadge, fmtTime } from '../mission/shared';

export const WAIT_TEXT: Record<string, string> = {
  signIn: 'waits for sign-in',
  rateLimit: 'BRAIN asked to slow down; resumes by itself',
  quota: 'waits for quota',
  pnlPreparing: 'BRAIN is preparing records; only outstanding records will retry',
};

function recordReadiness(t: Task) {
  const result = (t.checkpoint as { result?: { pnl?: unknown } } | null)?.result;
  const pnl = (t.kind === 'sync.pnl' ? result : result?.pnl) as {
    stored?: number; notReady?: number; unavailable?: number; failed?: number; left?: number;
  } | undefined;
  return pnl && typeof pnl.stored === 'number' ? { ...pnl, incomplete: Boolean(pnl.notReady || pnl.unavailable || pnl.failed || pnl.left) } : null;
}

/** One sync job: state, progress, the last message, and its controls. */
export function JobRow({ task: t, busy, onAction, flash, onResults }: { task: Task; busy: boolean; onAction: (id: string, a: TaskAction) => void; flash?: boolean; onResults?: () => void }) {
  const active = t.state === 'running' || t.state === 'queued' || t.state === 'waiting';
  const readiness = recordReadiness(t);
  const checkpoint = t.checkpoint as { pnlPendingCount?: number; pnlPending?: unknown[] } | null;
  const pending = checkpoint?.pnlPendingCount ?? checkpoint?.pnlPending?.length ?? 0;
  const pct = t.progress.total ? (t.progress.done / t.progress.total) * 100 : t.state === 'done' ? 100 : 0;
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (flash) ref.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }, [flash]);
  return (
    <div ref={ref} className={cn('min-w-0 transition-shadow duration-700', flash && 'ring-2 ring-accent ring-offset-2 ring-offset-s1')}>
      <div className="grid min-w-0 gap-2">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            {t.state === 'done' && readiness?.incomplete ? <Badge variant="gold">Partial data</Badge> : <StatusBadge status={t.state} />}
            {t.state === 'waiting' && t.waitReason ? <Badge variant="gold">{WAIT_TEXT[t.waitReason] ?? t.waitReason}</Badge> : null}
            <span className="min-w-0 flex-1 break-words text-sm font-semibold text-hi">{titleCaseJob(t.title)}</span>
          </div>
          <p className="mt-1 break-words text-xs text-md">{t.progress.message || (t.state === 'queued' ? 'queued' : '')}</p>
          {readiness ? <p className="mt-1 text-xs text-lo">{t.kind === 'sync.alphas' ? 'Alpha records saved · ' : ''}PnL stored in latest pass {readiness.stored}{pending ? ` · ${pending} outstanding` : ''}{readiness.notReady ? ` · ${readiness.notReady} preparing` : ''}{readiness.unavailable ? ` · ${readiness.unavailable} unavailable` : ''}{readiness.failed ? ` · ${readiness.failed} failed` : ''}</p> : null}
          {t.lastError && t.state !== 'done' ? <p className={cn('mt-1 break-words text-xs', t.state === 'queued' || t.state === 'waiting' ? 'text-gold-ink' : 'text-danger-ink')}>{t.lastError}</p> : null}
          <p className="mt-0.5 break-all font-data text-[11px] text-lo">
            {t.id} · created {fmtTime(t.createdAt)}
            {t.finishedAt ? ` · finished ${fmtTime(t.finishedAt)}` : ''}
          </p>
        </div>
        <div className="flex flex-wrap gap-1.5">
          {onResults ? <Button size="sm" variant="outline" onClick={onResults}>Results</Button> : null}
          {active ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction(t.id, 'pause')} aria-label={`Pause ${t.title}`}><Pause className="h-3.5 w-3.5" aria-hidden="true" /> Pause</Button>
          ) : null}
          {t.state === 'paused' ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction(t.id, 'resume')} aria-label={`Resume ${t.title}`}><Play className="h-3.5 w-3.5" aria-hidden="true" /> Resume</Button>
          ) : null}
          {t.state === 'failed' || t.state === 'cancelled' ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction(t.id, 'retry')} aria-label={`Retry ${t.title}`}><RotateCcw className="h-3.5 w-3.5" aria-hidden="true" /> Retry</Button>
          ) : null}
          {t.state === 'done' && pending > 0 ? (
            <Button size="sm" variant="outline" disabled={busy} onClick={() => onAction(t.id, 'retry')}>Continue remaining records</Button>
          ) : null}
          {active || t.state === 'paused' ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction(t.id, 'cancel')} aria-label={`Cancel ${t.title}`}><Square className="h-3.5 w-3.5" aria-hidden="true" /> Cancel</Button>
          ) : null}
          {t.state !== 'running' ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction(t.id, 'delete')} aria-label={`Delete ${t.title}`}><Trash2 className="h-3.5 w-3.5" aria-hidden="true" /></Button>
          ) : null}
        </div>
      </div>
      {t.state === 'running' ? <Progress className="mt-2" value={pct} /> : null}
    </div>
  );
}

/** Sync jobs with their progress and controls; the same tasks as everywhere else in Pitwall. */
export function Jobs({ jobs, busy, onAction, flashId }: { jobs: Task[]; busy: boolean; onAction: (id: string, a: TaskAction) => void; flashId?: string | null }) {
  return (
    <Card className="p-6">
      <SectionHeading as="h3" title="Sync jobs" eyebrow="Resumable: pause, resume or cancel any job; finished work is kept" className="[&_h3]:text-2xl" />
      {jobs.length === 0 ? (
        <p className="mt-4 text-sm text-lo">No sync jobs yet. “Sync everything” queues what a new account needs.</p>
      ) : (
        <ol className="mt-4 grid gap-3">
          {jobs.map((t) => (
            <li key={t.id} className="border-b border-border/60 pb-3 last:border-0">
              <JobRow task={t} busy={busy} onAction={onAction} flash={flashId === t.id} />
            </li>
          ))}
        </ol>
      )}
    </Card>
  );
}
