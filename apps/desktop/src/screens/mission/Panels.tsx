import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Card, EmptyState, Input, NativeSelect, SectionHeading, ToggleRow } from '@pitwall/ui';
import toast from 'react-hot-toast';
import { api, errorMessage, type Archetype, type Lesson, type ReviewItem, type Task, type TaskAction, type TaskLogEntry, type TaskStateName } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { Dialog, STRUCTURE_LABEL, StatusBadge, fmtTime } from './shared';
import { useScreenActive } from '../../lib/screenActive';
import { AlphaActions, metricsOf } from '../../components/AlphaActions';

function usePoll<T>(load: () => Promise<T>, ms: number): [T | null, () => void] {
  const screenActive = useScreenActive();
  const [data, setData] = useState<T | null>(null);
  const refresh = useCallback(() => {
    load()
      .then(setData)
      .catch((e) => toast.error(errorMessage(e)));
  }, [load]);
  useEffect(() => {
    if (!screenActive) return;
    refresh();
    const t = setInterval(refresh, ms);
    return () => clearInterval(t);
  }, [refresh, ms, screenActive]);
  return [data, refresh];
}

// ── Review queue ─────────────────────────────────────────────────────────────────────────────────

export function ReviewQueue({ onDossier }: { onDossier: (candidateId: string) => void }) {
  const [items, refresh] = usePoll(useCallback(() => api.reviewQueue(), []), 5000);
  async function decide(id: string, d: 'park' | 'shortlist') {
    try {
      await api.candidateReview(id, d);
      refresh();
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  if (items && items.length === 0) {
    return <EmptyState title="Nothing to review yet" body="Shortlisted candidates appear here with their dossier: description, funnel trail and statistics. Pitwall never submits; you decide." />;
  }
  return (
    <div className="grid gap-4">
      {(items ?? []).map((r: ReviewItem) => (
        <Card key={r.candidate.id} className="p-5">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0">
              <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{r.campaignName} · {r.candidate.structure ? STRUCTURE_LABEL[r.candidate.structure] : ''}</p>
              <p className="mt-1 break-all font-data text-sm text-hi">{r.candidate.expression}</p>
              {r.candidate.description ? <p className="mt-2 whitespace-pre-wrap text-xs leading-relaxed text-md">{r.candidate.description}</p> : null}
            </div>
            <div className="grid justify-items-end gap-2">
              <span className="font-data text-xl text-accent-ink">{r.candidate.score?.toFixed(2) ?? '—'}</span>
              <span className="font-body text-[10px] uppercase tracking-widest text-lo">score</span>
            </div>
          </div>
          <div className="mt-4 flex flex-wrap gap-2">
            <Button size="sm" variant="accent" onClick={() => onDossier(r.candidate.id)}>Open dossier</Button>
            {r.candidate.stage === 'parked' ? (
              <Button size="sm" variant="outline" onClick={() => decide(r.candidate.id, 'shortlist')}>Back to the shortlist</Button>
            ) : (
              <Button size="sm" variant="ghost" onClick={() => decide(r.candidate.id, 'park')}>Set aside</Button>
            )}
            {r.candidate.alphaId ? <Badge variant="neutral">{r.candidate.alphaId}</Badge> : null}
            <AlphaActions alphaId={r.candidate.alphaId} expression={r.candidate.expression} passes={r.candidate.stage !== 'parked'} {...metricsOf(r.candidate.metrics)} />
          </div>
        </Card>
      ))}
    </div>
  );
}

// ── Tasks ────────────────────────────────────────────────────────────────────────────────────────

const ACTIONS: Record<TaskStateName, TaskAction[]> = {
  queued: ['pause', 'cancel'],
  running: ['pause', 'cancel'],
  waiting: ['pause', 'cancel'],
  paused: ['resume', 'cancel', 'delete'],
  failed: ['retry', 'delete'],
  cancelled: ['retry', 'delete'],
  done: ['delete'],
};

export function TasksPanel() {
  const [filter, setFilter] = useState<TaskStateName | ''>('');
  const load = useCallback(() => api.tasks(filter ? [filter] : []), [filter]);
  const [tasks, refresh] = usePoll(load, 3000);
  const [open, setOpen] = useState<{ task: Task; log: TaskLogEntry[] } | null>(null);
  async function act(id: string, a: TaskAction) {
    try {
      await api.taskAction(id, a);
      refresh();
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  return (
    <Card className="p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SectionHeading as="h3" title="Tasks" eyebrow="Long work survives quitting, crashes and sign-outs; resume, retry or delete it here" className="[&_h3]:text-2xl" />
        <NativeSelect className="max-w-[12rem]" value={filter} onChange={(e) => setFilter(e.target.value as TaskStateName | '')} aria-label="Filter tasks">
          <option value="">every state</option>
          {(Object.keys(ACTIONS) as TaskStateName[]).map((s) => <option key={s} value={s}>{s}</option>)}
        </NativeSelect>
      </div>
      {tasks && tasks.length === 0 ? <p className="mt-4 text-sm text-lo">No tasks.</p> : null}
      <ul className="mt-4 grid gap-2">
        {(tasks ?? []).map((t) => (
          <li key={t.id} className="flex flex-wrap items-center justify-between gap-3 border border-border p-3">
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <StatusBadge status={t.state} />
                <button type="button" className="truncate text-left text-sm text-hi hover:text-accent-ink" onClick={() => api.taskView(t.id).then(setOpen).catch((e) => toast.error(errorMessage(e)))}>{t.title}</button>
              </div>
              <p className="mt-1 text-xs text-lo">
                {t.progress.message || '—'}
                {t.waitReason ? ` · waits for ${t.waitReason}` : ''}
                {t.attempts > 1 ? ` · attempt ${t.attempts}` : ''}
                {t.lastError ? ` · ${t.lastError}` : ''}
              </p>
            </div>
            <div className="flex flex-wrap gap-1">
              {ACTIONS[t.state].filter((a) => a !== 'retry' || t.kind !== 'campaign' || t.state !== 'cancelled').map((a) => (
                <Button key={a} size="sm" variant={a === 'delete' ? 'danger' : 'ghost'} onClick={() => act(t.id, a)}>{a}</Button>
              ))}
            </div>
          </li>
        ))}
      </ul>
      {open ? (
        <Dialog title={open.task.title} onClose={() => setOpen(null)}>
          <p className="text-sm text-md">{open.task.progress.message}</p>
          <ol className="mt-4 grid max-h-[50vh] gap-1 overflow-y-auto font-data text-xs">
            {open.log.map((l) => (
              <li key={l.id} className="grid grid-cols-[7rem_3rem_1fr] gap-2"><span className="text-lo">{fmtTime(l.at)}</span><span className={l.level === 'error' ? 'text-danger-ink' : l.level === 'warn' ? 'text-gold-ink' : 'text-lo'}>{l.level}</span><span className="text-md">{l.message}</span></li>
            ))}
          </ol>
        </Dialog>
      ) : null}
    </Card>
  );
}

// ── Lessons and archetypes ───────────────────────────────────────────────────────────────────────

export function KnowledgePanel() {
  const [status, setStatus] = useState<Lesson['status'] | ''>('');
  const loadLessons = useCallback(() => api.lessons(status || null), [status]);
  const [lessons, refreshLessons] = usePoll(loadLessons, 10_000);
  const [archetypes, refreshArchetypes] = usePoll(useCallback(() => api.archetypes(), []), 60_000);
  const [text, setText] = useState('');
  const run = (p: Promise<unknown>, after: () => void) => p.then(after).catch((e) => toast.error(errorMessage(e)));
  return (
    <div className="grid items-start gap-5 xl:grid-cols-2">
      <Card className="p-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <SectionHeading as="h3" title="Lessons" eyebrow="Proposed by campaigns; only verified lessons steer plans" className="[&_h3]:text-2xl" />
          <NativeSelect className="max-w-[10rem]" value={status} onChange={(e) => setStatus(e.target.value as Lesson['status'] | '')} aria-label="Filter lessons">
            <option value="">all</option>
            <option value="proposed">proposed</option>
            <option value="verified">verified</option>
            <option value="retired">retired</option>
          </NativeSelect>
        </div>
        <form
          className="mt-4 flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (text.trim()) run(api.lessonAdd(text), () => (setText(''), refreshLessons()));
          }}
        >
          <Input value={text} onChange={(e) => setText(e.target.value)} placeholder="Write a lesson of your own" aria-label="New lesson" />
          <Button type="submit" variant="outline" disabled={!text.trim()}>Add</Button>
        </form>
        <ul className="mt-4 grid gap-2">
          {(lessons ?? []).map((l) => (
            <li key={l.id} className="border border-border p-3">
              <div className="flex items-center gap-2">
                <Badge variant={l.status === 'verified' ? 'success' : l.status === 'retired' ? 'neutral' : 'gold'}>{l.status}</Badge>
                <span className="text-[11px] text-lo">{l.source} · {fmtTime(l.createdAt)}</span>
              </div>
              <p className="mt-2 text-sm text-md">{l.statement}</p>
              <div className="mt-2 flex flex-wrap gap-1">
                {l.status !== 'verified' ? <Button size="sm" variant="ghost" onClick={() => run(api.lessonUpdate(l.id, null, 'verified'), refreshLessons)}>Verify</Button> : null}
                {l.status !== 'retired' ? <Button size="sm" variant="ghost" onClick={() => run(api.lessonUpdate(l.id, null, 'retired'), refreshLessons)}>Retire</Button> : null}
                <Button size="sm" variant="ghost" onClick={() => run(api.lessonDelete(l.id), refreshLessons)}>Delete</Button>
              </div>
            </li>
          ))}
          {lessons && lessons.length === 0 ? <li className="text-sm text-lo">No lessons yet. Finished campaigns propose them from their evidence.</li> : null}
        </ul>
      </Card>
      <Card className="p-6">
        <SectionHeading as="h3" title="Archetypes" eyebrow="Idea templates with an economic rationale; the generator fills their slots" className="[&_h3]:text-2xl" />
        <ul className="mt-4 grid gap-2">
          {(archetypes ?? []).map((a: Archetype) => (
            <li key={a.id} className="border border-border p-3">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <p className="text-sm text-hi">{a.name} <span className="text-[11px] text-lo">v{a.version} · {STRUCTURE_LABEL[a.structure]}</span></p>
                  <p className="mt-1 break-all font-data text-xs text-accent-ink">{a.template}</p>
                  <p className="mt-1 text-xs leading-relaxed text-md">{a.rationale}</p>
                </div>
                <ToggleRow label="" aria-label={`Use ${a.name}`} checked={a.enabled} onChange={(e) => run(api.archetypeEnable(a.id, e.target.checked), refreshArchetypes)} />
              </div>
            </li>
          ))}
        </ul>
        {archetypes ? <p className="mt-3 text-xs text-lo">{fmtInt(archetypes.filter((a) => a.enabled).length)} of {fmtInt(archetypes.length)} in use.</p> : null}
      </Card>
    </div>
  );
}
