import { useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Input, SectionHeading } from '@pitwall/ui';
import { ListOrdered, Play, Repeat } from 'lucide-react';
import { api, errorMessage, type AlphaKind, type ManualRequest, type Preflight, type Queued, type SimSettings } from '../../ipc';
import { SweepPicker, sweepSettings, useSweep } from '../../components/Sweep';
import { openQueue } from '../../lib/intent';
import { sendToWorkbench } from '../../lib/workbenchDraft';
import { HypothesisPicker, useHypothesisChoice } from './HypothesisPicker';
import { windowVariants } from './variants';

/** What the Workbench is about to simulate: a regular alpha's expression or a SuperAlpha's two parts. */
export interface Draft {
  kind: AlphaKind;
  expression: string;
  selection?: string;
  combo?: string;
}

/**
 * Simulating from the Workbench: the pre-flight (settings for this account and alpha type, a repeat
 * of earlier work, the family's trial count, the cost), then Simulate. Plateau variants move each
 * window of a regular alpha to its neighbours. Results arrive in Queue → Workbench; a notice says
 * when they are done. How many go to BRAIN at once is the one global setting, at the top right of the Workbench.
 */
export function SimulateCard({ draft, settings, simulatable, onOpenQueue }: { draft: Draft; settings: SimSettings | null; simulatable: boolean; onOpenQueue?: () => void }) {
  const source = draft.expression;
  const isSuper = draft.kind === 'SUPER';
  const [pf, setPf] = useState<Preflight | null>(null);
  const [label, setLabel] = useState('');
  const [variants, setVariants] = useState(false);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<Queued[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const choice = useHypothesisChoice();
  const hypothesisId = choice.effective;
  const [sweep, setSweep] = useSweep('workbench');

  const request = (expression: string, label: string | null, s: SimSettings = settings as SimSettings): ManualRequest => ({ kind: draft.kind, expression: isSuper ? '' : expression, selection: isSuper ? (draft.selection ?? '') : null, combo: isSuper ? (draft.combo ?? '') : null, settings: s, label, hypothesisId });
  const key = JSON.stringify([draft, settings, hypothesisId, choice.version]);
  useEffect(() => {
    if (!settings) return;
    const id = setTimeout(() => {
      api.simPreflight(request(source, null)).then(setPf).catch((e) => setError(errorMessage(e)));
    }, 250);
    return () => clearTimeout(id);
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps

  // Plateau variants rewrite a Fast Expression's windows; a Python alpha's code is left as written.
  const possible = isSuper || String(settings?.language ?? '').toUpperCase() === 'PYTHON' ? [] : windowVariants(source);
  const extra = variants ? possible : [];
  const settingsCount = settings && !isSuper ? sweepSettings(settings, sweep).length : 1;
  const total = (1 + extra.length) * settingsCount;

  async function simulate(allowRepeat: boolean) {
    if (!settings) return;
    setBusy(true);
    setError(null);
    try {
      // Every expression (and plateau variant) in every setting chosen under "Also try in".
      const all = isSuper ? [settings] : sweepSettings(settings, sweep);
      const requests = all.flatMap((s) => [source, ...extra].map((expression, i) => request(expression, label.trim() ? (i ? `${label.trim()} · variant ${i}` : label.trim()) : null, s)));
      setResult(await api.simQueue(requests, allowRepeat));
      choice.refresh();
      setPf(await api.simPreflight(request(source, null)));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const blocked = !settings || !simulatable || (pf?.settingsProblems.length ?? 0) > 0;
  const queued = result?.filter((q) => q.trialId).length ?? 0;
  const reused = result?.filter((q) => q.reused).length ?? 0;
  const failed = result?.filter((q) => q.error) ?? [];

  return (
    <Card className="p-5">
      <SectionHeading
        as="h3"
        title={isSuper ? 'Simulate SuperAlpha' : 'Simulate'}
        eyebrow={isSuper ? 'Its own job, with SuperAlpha settings; never sent twice' : 'Through the crash-safe queue; never sent twice'}
        action={onOpenQueue ? <Button size="sm" variant="ghost" onClick={onOpenQueue}><ListOrdered className="h-4 w-4" aria-hidden="true" /> Queue</Button> : undefined}
        className="[&_h3]:text-2xl [&_.ah-accent-rule]:mb-4"
      />
      <HypothesisPicker choice={choice} budget={pf?.hypothesis ?? null} />
      {pf ? (
        <div className="mt-4 grid gap-2 text-sm">
          <div className="flex flex-wrap gap-2">
            {isSuper ? <Badge variant="gold">SuperAlpha</Badge> : null}
            {isSuper
              ? pf.parts.map((p) => <Badge key={p.part} variant={p.simulatable ? 'success' : 'danger'}>{p.part} {p.simulatable ? 'compiles' : 'does not compile'}</Badge>)
              : <Badge variant={pf.simulatable ? 'success' : 'danger'}>{pf.simulatable ? 'compiles' : 'does not compile'}</Badge>}
            {pf.structure ? <Badge variant="accent">{pf.structure}</Badge> : null}
            <Badge variant={pf.cost ? 'neutral' : 'gold'}>{pf.cost ? `costs ${pf.cost} simulation` : 'costs nothing'}</Badge>
            {pf.familyTrials ? <Badge variant={pf.familyTrials > 20 ? 'gold' : 'neutral'}>{pf.familyTrials} earlier tries in this family</Badge> : null}
          </div>
          {isSuper ? pf.parts.filter((p) => p.firstError).map((p) => <p key={p.part} className="text-xs text-danger-ink">{p.firstError}</p>) : null}
          {pf.settingsProblems.map((p) => <p key={p} className="text-xs text-danger-ink">{p}</p>)}
          {pf.sentAs?.length ? (
            <div className="grid gap-0.5 text-[11px]">
              <span className="text-lo">Goes out with every keyword written out:</span>
              {pf.sentAs.map((t) => <code key={t} className="block overflow-x-auto whitespace-pre font-data text-md">{t}</code>)}
            </div>
          ) : null}
          {pf.meaning?.length ? (
            <div className="grid gap-1 border border-gold/40 bg-gold/5 px-2 py-1.5 text-[11px]">
              <span className="font-semibold text-gold-ink">Data and operators that do not suit each other</span>
              {pf.meaning.map((m) => (
                <span key={`${m.operator}-${m.field}-${m.problem}`} className={m.level === 'wrong' ? 'text-danger-ink' : 'text-md'}>
                  <code className="font-data">{m.operator}</code> on <code className="font-data">{m.field}</code>: {m.problem}
                  {m.fix ? <span className="text-lo"> (fix: {m.fix})</span> : null}
                </span>
              ))}
              {pf.sensible ? (
                <span className="flex flex-wrap items-center gap-2">
                  <code className="min-w-0 flex-1 overflow-x-auto whitespace-pre font-data text-md">{pf.sensible}</code>
                  <Button size="sm" variant="outline" onClick={() => sendToWorkbench({ expression: pf.sensible ?? '' })}>Use this</Button>
                </span>
              ) : null}
            </div>
          ) : null}
          {pf.duplicate ? (
            <p className="text-xs text-gold-ink">
              Already simulated{pf.duplicate.kind === 'mirrored' ? ' (an alpha in your account)' : ''}: {pf.duplicate.alphaId ?? `trial ${pf.duplicate.kind === 'trial' ? pf.duplicate.trialId : ''}`}. Simulate reuses that result at no cost.
            </p>
          ) : null}
          {pf.nearSubmitted ? (
            <p className="text-xs text-gold-ink">
              Near copy: {pf.nearSubmitted.why}. Change the data or the idea before spending a simulation on it.
            </p>
          ) : null}
          {pf.familyTrials > 20 ? <p className="text-xs text-md">Every try counts against this family's deflated Sharpe; a new idea may be worth more than another variant.</p> : null}
        </div>
      ) : null}
      {settings && !isSuper ? <SweepPicker className="mt-4" base={settings} value={sweep} onChange={setSweep} /> : null}
      <div className="mt-4 flex flex-wrap items-end gap-3">
        <Input className="max-w-xs" value={label} onChange={(e) => setLabel(e.target.value)} placeholder="Label (optional)" aria-label="Label" />
        {isSuper ? null : <Checkbox label={`Plateau variants (${possible.length})`} checked={variants} onChange={(e) => setVariants(e.target.checked)} disabled={possible.length === 0} />}
        <Button variant="fire" loading={busy} disabled={blocked} onClick={() => simulate(false)}>
          <Play className="h-4 w-4" aria-hidden="true" /> {pf?.duplicate && total === 1 ? 'Use earlier result' : `Simulate${total > 1 ? ` ${total}` : ''}`}
        </Button>
        {pf?.duplicate ? (
          <Button variant="outline" disabled={blocked || busy} onClick={() => simulate(true)} title="Spend a simulation on the same request again">
            <Repeat className="h-4 w-4" aria-hidden="true" /> Simulate again anyway
          </Button>
        ) : null}
      </div>
      {error ? <Callout tone="danger" className="mt-3">{error}</Callout> : null}
      {result ? (
        <p className="mt-3 text-xs text-md">
          {queued ? `${queued} queued. ` : ''}
          {reused ? `${reused} reused an earlier result. ` : ''}
          {failed.length ? `${failed.length} not sent: ${failed.map((f) => f.error).join('; ')}. ` : ''}
          {queued || reused ? (
            <>
              Follow {queued + reused === 1 ? 'it' : 'them'} in{' '}
              <button type="button" className="underline" onClick={() => openQueue(isSuper ? 'superalpha' : 'workbench')}>
                Queue → {isSuper ? 'SuperAlphas' : 'Workbench'}
              </button>
              .
            </>
          ) : null}
        </p>
      ) : (
        <p className="mt-3 text-[11px] text-lo">Results appear in Queue → {isSuper ? 'SuperAlphas' : 'Workbench'} (with your earlier simulations) and in the ledger.</p>
      )}
    </Card>
  );
}
