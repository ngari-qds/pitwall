import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Input, Panel, SectionHeading, cn } from '@pitwall/ui';
import { CheckCircle2, CircleDashed, Download, FlaskConical, PenLine, Send, XCircle } from 'lucide-react';
import { api, errorMessage, type BrainCompetition, type ChecklistItem, type Instrument, type Review, type ReviewStep } from '../../ipc';
import { openWorkspace } from '../../lib/intent';
import { fmtTime } from '../mission/shared';
import { RobustnessPanel } from './RobustnessPanel';

const STEP_ARG: Record<ReviewStep, 'checks' | 'self' | 'prod' | 'merged'> = {
  checks: 'checks',
  selfCorrelation: 'self',
  prodCorrelation: 'prod',
  merged: 'merged',
};

const tone = { pass: 'success', fail: 'danger', warn: 'gold', pending: 'neutral', skip: 'neutral' } as const;

function Icon({ state }: { state: ChecklistItem['state'] }) {
  if (state === 'pass') return <CheckCircle2 className="h-4 w-4 text-success-ink" aria-hidden="true" />;
  if (state === 'fail') return <XCircle className="h-4 w-4 text-danger-ink" aria-hidden="true" />;
  return <CircleDashed className="h-4 w-4 text-lo" aria-hidden="true" />;
}

/** Numbers under `before` and `after` (at the top or under `stats`), side by side. */
function BeforeAfter({ merged }: { merged: Record<string, unknown> }) {
  const root = (merged.stats as Record<string, unknown> | undefined) ?? merged;
  const before = root.before as Record<string, unknown> | undefined;
  const after = root.after as Record<string, unknown> | undefined;
  if (!before || !after) return <pre className="mt-2 max-h-40 overflow-auto bg-s2 p-2 font-data text-[11px] text-md">{JSON.stringify(merged, null, 2)}</pre>;
  const keys = Object.keys(before).filter((k) => typeof before[k] === 'number' && typeof after[k] === 'number');
  return (
    <table className="mt-2 w-full table-fixed text-xs">
      <thead>
        <tr className="text-lo">
          <th className="text-left font-normal">Merged</th>
          <th className="text-right font-normal">before</th>
          <th className="text-right font-normal">after</th>
          <th className="text-right font-normal">change</th>
        </tr>
      </thead>
      <tbody>
        {keys.map((k) => {
          const b = before[k] as number;
          const a = after[k] as number;
          return (
            <tr key={k} className="border-t border-border/60">
              <td className="break-all py-1 text-md">{k}</td>
              <td className="py-1 text-right font-data text-hi">{b.toFixed(3)}</td>
              <td className="py-1 text-right font-data text-hi">{a.toFixed(3)}</td>
              <td className={`py-1 text-right font-data ${a - b >= 0 ? 'text-success-ink' : 'text-danger-ink'}`}>{(a - b >= 0 ? '+' : '') + (a - b).toFixed(3)}</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

const blocking = (c: ChecklistItem) => c.required && (c.state === 'fail' || c.state === 'pending') && !c.waiver;

/** One checklist line: what it found, and what can be done about it (fetch, run, or waive with a reason). */
function Item({ item, review, busy, onFetch, onRun, onWaive }: { item: ChecklistItem; review: Review; busy: string | null; onFetch: () => void; onRun: () => void; onWaive: (reason: string) => Promise<boolean> }) {
  const [waiving, setWaiving] = useState(false);
  const [reason, setReason] = useState('');
  const r = review.record;
  const runnable = (item.key === 'plateau' || item.key === 'ablation') && item.state === 'pending';
  const state = item.waiver ? 'waived' : item.state;
  return (
    <li className={cn('rounded-sm border bg-s1 p-2.5', blocking(item) ? 'border-danger/40' : 'border-border')}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <Icon state={item.waiver ? 'pass' : item.state} />
          <span className="text-sm text-hi">{item.label}</span>
          {item.required ? null : <span className="text-[11px] text-lo">optional</span>}
          <Badge variant={item.waiver ? 'gold' : tone[item.state]}>{state}</Badge>
        </div>
        <div className="flex flex-wrap gap-1">
          {item.step ? (
            <Button size="sm" variant="ghost" loading={busy === item.key} disabled={busy !== null} onClick={onFetch}>
              {item.fetchedAt ? 'Refresh' : 'Fetch'}
            </Button>
          ) : null}
          {runnable ? (
            <Button size="sm" variant="ghost" loading={busy === item.key} disabled={busy !== null} onClick={onRun} title="Queue this instrument's variants as diagnostic simulations">
              <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Run
            </Button>
          ) : null}
          {item.waivable && blocking(item) ? (
            <Button size="sm" variant="ghost" aria-expanded={waiving} onClick={() => setWaiving(!waiving)} title="Accept it as it is, with a reason that stays on record">
              <PenLine className="h-3.5 w-3.5" aria-hidden="true" /> Waive
            </Button>
          ) : null}
        </div>
      </div>
      <p className="mt-1 break-words pl-6 text-xs text-md">
        {item.detail}
        {item.fetchedAt ? ` · fetched ${fmtTime(item.fetchedAt)}` : ''}
      </p>
      {item.waiver ? (
        <p className="mt-1 break-words pl-6 text-xs text-gold-ink">
          Waived {fmtTime(item.waiver.at)}: {item.waiver.reason}
        </p>
      ) : null}
      {waiving ? (
        <form
          className="mt-2 flex flex-wrap gap-2 pl-6"
          onSubmit={async (e) => {
            e.preventDefault();
            if (await onWaive(reason)) {
              setWaiving(false);
              setReason('');
            }
          }}
        >
          <Input className="min-w-0 flex-1 basis-56" value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Why it is acceptable as it is (kept for good)" aria-label={`Reason to waive ${item.label}`} />
          <Button type="submit" size="sm" variant="outline" disabled={!reason.trim()}>
            Waive
          </Button>
        </form>
      ) : null}
      {item.key === 'checks' && r.checks ? (
        <ul className="mt-2 grid gap-1 pl-6 text-xs">
          {r.checks.map((c) => (
            <li key={c.name} className="flex justify-between gap-3">
              <span className={cn('break-all', c.result === 'FAIL' ? 'text-danger-ink' : 'text-md')}>{c.name}</span>
              <span className="shrink-0 font-data text-lo">
                {String(c.value ?? '')}
                {c.limit !== undefined && c.limit !== null ? ` / ${String(c.limit)}` : ''} · {c.result}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
      {item.key === 'merged' && r.merged ? (
        <div className="pl-6">
          <BeforeAfter merged={r.merged} />
        </div>
      ) : null}
    </li>
  );
}

/**
 * The pre-submission checklist: what BRAIN says (checks, self- and production correlation, merged
 * performance), fetched and recorded step by step, and what the research record says (a sealed
 * hypothesis, the held-out period, the deflated Sharpe, plateau and ablation, a description, a
 * better sibling). Submit appears only when every required item passes or is waived with a written
 * reason, and still needs your confirmation.
 */
type SubmitReviewProps = {
  alphaId: string;
  competition?: BrainCompetition;
  onClose?: () => void;
  onSubmitted?: () => void;
};

export function SubmitReview(props: SubmitReviewProps) {
  return <ReviewChecklist key={`${props.alphaId}:${props.competition?.id ?? ''}`} {...props} />;
}

function ReviewChecklist({ alphaId, competition, onClose, onSubmitted }: SubmitReviewProps) {
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [robustKey, setRobustKey] = useState(0);
  const [batch, setBatch] = useState(false);
  const stop = useRef(false);
  useEffect(() => () => { stop.current = true; }, []);

  const load = useCallback(() => {
    api.submissionReview(alphaId).then(setReview).catch((e) => setError(errorMessage(e)));
  }, [alphaId]);
  useEffect(load, [load]);

  async function fetchStep(item: ChecklistItem) {
    if (!item.step) return;
    setBusy(item.key);
    setError(null);
    try {
      setReview(await api.submissionFetch(alphaId, STEP_ARG[item.step]));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function fetchAll() {
    if (!review) return;
    stop.current = false;
    setBatch(true);
    setError(null);
    try {
      for (const item of review.checklist) {
        if (stop.current) break;
        if (!item.step || item.fetchedAt || !item.required) continue;
        setBusy(item.key);
        setReview(await api.submissionFetch(alphaId, STEP_ARG[item.step]));
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
      setBatch(false);
    }
  }

  async function runInstrument(item: ChecklistItem) {
    setBusy(item.key);
    setError(null);
    try {
      await api.robustnessRun(alphaId, [item.key as Instrument]);
      setRobustKey((k) => k + 1);
      load();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function waive(item: ChecklistItem, reason: string) {
    try {
      setReview(await api.submissionWaive(alphaId, item.key, reason));
      return true;
    } catch (e) {
      setError(errorMessage(e));
      return false;
    }
  }

  async function submit() {
    setBusy('submit');
    setError(null);
    try {
      const r = competition
        ? await api.competitionSubmit(competition.id, alphaId, confirm)
        : await api.submissionSubmit(alphaId, confirm);
      setReview(r.review);
      if (r.outcome.outcome === 'submitted') {
        setDone(competition
          ? 'BRAIN accepted the Alpha submission. Competition scoring updates separately.'
          : 'Submitted. BRAIN now lists this alpha as active.');
        onSubmitted?.();
      } else if (r.outcome.outcome === 'pending') setDone('BRAIN is still processing the submission; its status updates on the next alpha sync.');
      else setError(r.outcome.message);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  if (!review) return error ? <Callout tone="danger">{error}</Callout> : null;
  const r = review.record;
  const open = review.checklist.filter(blocking).length;
  const research = review.checklist.filter((c) => !c.step);
  const brain = review.checklist.filter((c) => c.step);
  const missingBrain = brain.filter((c) => c.required && !c.fetchedAt).length;
  const regular = !review.checklist.some((c) => (c.key === 'plateau' || c.key === 'ablation') && c.state === 'skip' && !c.required);
  return (
    <Card className="p-6">
      <SectionHeading
        as="h3"
        title={competition ? `Submit ${alphaId} for ${competition.name}` : `Submit ${alphaId}`}
        eyebrow="BRAIN's answers are fetched and recorded; the research record is checked; nothing is submitted without your click"
        action={onClose ? <Button size="sm" variant="ghost" onClick={onClose}>Close</Button> : undefined}
        className="[&_h3]:text-2xl"
      />
      {competition ? <p className="mt-2 text-sm text-md">BRAIN records one Alpha submission and handles scoring for the competitions it matches.</p> : null}
      <div className="mt-3 flex flex-wrap items-center gap-2">
        {review.status ? <Badge variant={review.status === 'ACTIVE' ? 'success' : 'neutral'}>{review.status}</Badge> : null}
        <Badge variant={open ? 'danger' : 'success'}>{open ? `${open} open` : 'all clear'}</Badge>
        {open ? <Button size="sm" variant="outline" onClick={() => { onClose?.(); openWorkspace('repair', alphaId); }}>Alpha Repair</Button> : null}
        {r.submittedAt ? <span className="text-xs text-md">Submitted {fmtTime(r.submittedAt)} · {r.submitResult}</span> : null}
        {batch ? <Button size="sm" variant="outline" onClick={() => { stop.current = true; }}>Pause after current read</Button> : <Button size="sm" variant="outline" disabled={busy !== null || !missingBrain} onClick={fetchAll}><Download className="h-4 w-4" aria-hidden="true" /> Fetch {missingBrain} remaining BRAIN checks</Button>}
      </div>

      <div className="mt-4 grid items-start gap-4 xl:grid-cols-2">
        <div className="grid gap-2">
          <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-accent-ink">The research record</p>
          <ol className="grid gap-2">
            {research.map((item) => (
              <Item key={item.key} item={item} review={review} busy={busy} onFetch={() => undefined} onRun={() => runInstrument(item)} onWaive={(why) => waive(item, why)} />
            ))}
          </ol>
        </div>
        <div className="grid gap-2">
          <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-accent-ink">What BRAIN says</p>
          <ol className="grid gap-2">
            {brain.map((item) => (
              <Item key={item.key} item={item} review={review} busy={busy} onFetch={() => fetchStep(item)} onRun={() => undefined} onWaive={(why) => waive(item, why)} />
            ))}
          </ol>
        </div>
      </div>

      {regular ? (
        <Panel id="submit.robustness" flat className="mt-4" title="Robustness" summary="Plateau, ablation, ladders, rank test, transfer; each costs what it says" defaultOpen={false}>
          <RobustnessPanel key={robustKey} alphaId={alphaId} onChanged={load} />
        </Panel>
      ) : null}

      {error ? <Callout tone="danger" className="mt-4">{error}</Callout> : null}
      {done ? <Callout tone="success" className="mt-4">{done}</Callout> : null}
      {review.blockers.length && !r.submittedAt ? (
        <Callout tone="gold" className="mt-4" title="Before you can submit">
          <ul className="grid gap-1">{review.blockers.map((b) => <li key={b}>{b}</li>)}</ul>
          <p className="mt-2 text-xs">Fix each, or waive it with a reason that stays on record. BRAIN's own checks cannot be waived.</p>
        </Callout>
      ) : null}
      {review.ready ? (
        <div className="mt-5 flex flex-wrap items-center justify-between gap-3 border border-border p-4">
          <Checkbox label={competition ? `I want to submit this Alpha to BRAIN for ${competition.name}` : 'I have read this review and want to submit this alpha'} checked={confirm} onChange={(e) => setConfirm(e.target.checked)} />
          <Button variant="fire" disabled={!confirm || busy !== null} loading={busy === 'submit'} onClick={submit}>
            <Send className="h-4 w-4" aria-hidden="true" /> Submit to BRAIN
          </Button>
        </div>
      ) : null}
    </Card>
  );
}
