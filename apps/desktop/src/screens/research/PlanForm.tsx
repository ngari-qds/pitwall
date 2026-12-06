import { useEffect, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react';
import { Button, Callout, Field, Input, NativeSelect, Stepper, Textarea, cn } from '@pitwall/ui';
import { Save } from 'lucide-react';
import type { Horizon, Hypothesis, HypothesisDraft } from '../../ipc';
import { EMPTY_DRAFT, missingForSeal } from '../../lib/hypothesis';

const draftOf = (h: Hypothesis | null): HypothesisDraft => {
  if (!h) return { ...EMPTY_DRAFT, scope: [] };
  const { title, idea, mechanism, counterparty, dataRationale, expectedSign, horizonClass, expectedTurnoverBand, scope, killCriteria, budgetSims, testPeriod } = h;
  return { title, idea, mechanism, counterparty, dataRationale, expectedSign, horizonClass, expectedTurnoverBand, scope: [...scope], killCriteria, budgetSims, testPeriod };
};

const splitPeriod = (p: string | null): [string, string] => {
  const [a = '', b = ''] = (p ?? '').split('..');
  return [a, b];
};

const scopeText = (s: string[]) => s.join(', ');
const parseScope = (t: string) =>
  t
    .split(',')
    .map((x) => x.trim())
    .filter(Boolean);

/**
 * The pre-registration, written before simulating: the idea and why it should work on the left,
 * how it will be judged on the right. It can change until it is sealed; after that it is the
 * record, and second thoughts go in a note.
 */
export function PlanForm({ hypothesis, onSave, saving }: { hypothesis: Hypothesis | null; onSave: (d: HypothesisDraft) => void; saving: boolean }) {
  const [d, setD] = useState<HypothesisDraft>(() => draftOf(hypothesis));
  const [scope, setScope] = useState(() => scopeText(draftOf(hypothesis).scope));
  const [from, setFrom] = useState(() => splitPeriod(hypothesis?.testPeriod ?? null)[0]);
  const [to, setTo] = useState(() => splitPeriod(hypothesis?.testPeriod ?? null)[1]);
  useEffect(() => {
    const next = draftOf(hypothesis);
    setD(next);
    setScope(scopeText(next.scope));
    const [a, b] = splitPeriod(next.testPeriod);
    setFrom(a);
    setTo(b);
  }, [hypothesis?.id, hypothesis?.updatedAt]); // eslint-disable-line react-hooks/exhaustive-deps

  const [part, setPart] = useState<'idea' | 'judged'>('idea');
  const set = <K extends keyof HypothesisDraft>(k: K, v: HypothesisDraft[K]) => setD((cur) => ({ ...cur, [k]: v }));
  const full: HypothesisDraft = { ...d, scope: parseScope(scope), testPeriod: from && to ? `${from}..${to}` : null };
  const missing = missingForSeal(full);
  const periodProblem = (from || to) && !(from && to) ? 'give both ends of the held-out period' : from && to && from >= to ? 'the held-out period ends before it starts' : null;

  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (!periodProblem) onSave(full);
      }}
    >
      <Stepper
        steps={[
          { id: 'idea', title: 'The idea', summary: d.title.trim() || 'title, idea, mechanism, counterparty, data', done: !!d.title.trim() && !!d.idea.trim() },
          { id: 'judged', title: 'How it will be judged', summary: missing.length ? `still to write: ${missing.length}` : 'ready to seal once saved', done: !missing.length },
        ]}
        current={part}
        onChange={(id) => setPart(id as 'idea' | 'judged')}
      >
        {part === 'idea' ? (
          <div className="grid gap-3 lg:grid-cols-2 [&>*:last-child]:lg:col-span-2">
            <Field label="Title">
              <Input value={d.title} onChange={(e) => set('title', e.target.value)} placeholder="Analyst revisions lead price" required />
            </Field>
            <Field label="Idea">
              <GrowArea value={d.idea} onChange={(e) => set('idea', e.target.value)} placeholder="One or two sentences: what you expect to see" />
            </Field>
            <Field label="Mechanism">
              <GrowArea value={d.mechanism} onChange={(e) => set('mechanism', e.target.value)} placeholder="Why should the effect exist at all?" />
            </Field>
            <Field label="Counterparty">
              <GrowArea value={d.counterparty} onChange={(e) => set('counterparty', e.target.value)} placeholder="Who is on the other side, and why do they keep losing?" />
            </Field>
            <Field label="Why this data">
              <GrowArea value={d.dataRationale} onChange={(e) => set('dataRationale', e.target.value)} placeholder="Why these fields carry the effect" />
            </Field>
          </div>
        ) : (
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="Expected sign">
              <NativeSelect value={d.expectedSign == null ? '' : String(d.expectedSign)} onChange={(e) => set('expectedSign', e.target.value ? Number(e.target.value) : null)}>
                <option value="">Not decided</option>
                <option value="1">Positive (+1)</option>
                <option value="-1">Negative (−1)</option>
              </NativeSelect>
            </Field>
            <Field label="Horizon">
              <NativeSelect value={d.horizonClass ?? ''} onChange={(e) => set('horizonClass', (e.target.value || null) as Horizon | null)}>
                <option value="">Not decided</option>
                <option value="fast">Fast (days)</option>
                <option value="medium">Medium (weeks)</option>
                <option value="slow">Slow (months)</option>
              </NativeSelect>
            </Field>
            <Field label="Simulation budget">
              <Input type="number" min={1} value={d.budgetSims ?? ''} onChange={(e) => set('budgetSims', e.target.value ? Math.max(1, Math.round(Number(e.target.value))) : null)} placeholder="simulations it may spend" />
            </Field>
            <Field label="Expected turnover">
              <Input value={d.expectedTurnoverBand ?? ''} onChange={(e) => set('expectedTurnoverBand', e.target.value || null)} placeholder="10–30%" />
            </Field>
            <Field label="Scope (region·delay, …)">
              <Input value={scope} onChange={(e) => setScope(e.target.value)} placeholder="USA·1, EUR·1" />
            </Field>
            <Field label="Held-out period" error={periodProblem ?? undefined}>
              <div className="grid grid-cols-2 gap-2">
                <Input type="date" value={from} onChange={(e) => setFrom(e.target.value)} aria-label="Held-out from" />
                <Input type="date" value={to} onChange={(e) => setTo(e.target.value)} aria-label="Held-out to" />
              </div>
            </Field>
            <Field label="Kill criteria" className="sm:col-span-2">
              <GrowArea value={d.killCriteria} onChange={(e) => set('killCriteria', e.target.value)} placeholder="What result would make you drop the idea? Write it now." />
            </Field>
          </div>
        )}
      </Stepper>
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-3">
        <p className="min-w-0 flex-1 text-xs text-lo">{missing.length ? `Before sealing, write: ${missing.join(', ')}.` : 'Ready to seal once saved.'}</p>
        {part === 'idea' ? (
          <Button variant="ghost" onClick={() => setPart('judged')}>
            How it will be judged →
          </Button>
        ) : (
          <Button variant="ghost" onClick={() => setPart('idea')}>
            ← The idea
          </Button>
        )}
        <Button type="submit" variant="accent" loading={saving} disabled={!d.title.trim() || !!periodProblem}>
          <Save className="h-4 w-4" aria-hidden="true" /> {hypothesis ? 'Save the plan' : 'Create the draft'}
        </Button>
      </div>
    </form>
  );
}

function Item({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid gap-1">
      <dt className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</dt>
      <dd className="m-0 whitespace-pre-wrap break-words text-sm leading-relaxed text-hi">{children || <span className="text-lo">—</span>}</dd>
    </div>
  );
}

/** A sealed plan, as it was written. */
export function PlanRecord({ h }: { h: Hypothesis }) {
  return (
    <div className="grid gap-4">
      <Callout tone="accent">This plan was sealed before simulating and cannot change. Second thoughts go in a note on the Log tab, with the date.</Callout>
      <dl className="grid gap-5 lg:grid-cols-2">
        <div className="grid content-start gap-4">
          <Item label="Idea">{h.idea}</Item>
          <Item label="Mechanism">{h.mechanism}</Item>
          <Item label="Counterparty">{h.counterparty}</Item>
          <Item label="Why this data">{h.dataRationale}</Item>
        </div>
        <div className="grid content-start gap-4">
          <div className="grid grid-cols-2 gap-4">
            <Item label="Expected sign">{h.expectedSign == null ? '' : h.expectedSign > 0 ? 'Positive' : 'Negative'}</Item>
            <Item label="Horizon">{h.horizonClass ?? ''}</Item>
            <Item label="Budget">{h.budgetSims == null ? '' : `${h.budgetSims} simulations`}</Item>
            <Item label="Expected turnover">{h.expectedTurnoverBand ?? ''}</Item>
          </div>
          <Item label="Scope">{h.scope.join(', ')}</Item>
          <Item label="Held-out period">{h.testPeriod?.replace('..', ' to ') ?? ''}</Item>
          <Item label="Kill criteria">{h.killCriteria}</Item>
        </div>
      </dl>
    </div>
  );
}

/** A text area one line tall that grows with what is written in it (and fits a loaded plan). */
function GrowArea({ className, ...props }: ComponentProps<typeof Textarea>) {
  const ref = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight + 2}px`;
  }, [props.value]);
  return <Textarea ref={ref} rows={1} className={cn('min-h-11 resize-none overflow-hidden py-2.5', className)} {...props} />;
}
