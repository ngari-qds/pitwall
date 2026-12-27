import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, StepNav, Stepper, ToggleRow, cn, useStep } from '@pitwall/ui';
import { Download, Flame, LineChart, Scale, Settings2, Sparkles } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type OsmosisAlpha, type OsmosisApplyReport, type OsmosisComparison, type OsmosisMethodResult, type OsmosisOptions, type OsmosisScope, type OsmosisView } from '../../ipc';
import { Drawer } from '../../components/Drawer';
import { fmtInt } from '../../lib/format';
import { useRemembered } from '../../lib/useRemembered';
import { AllocationBars, ContributionTable, MethodCards } from './Methods';

type StepId = 'count' | 'method' | 'allocate';
const STEPS: StepId[] = ['count', 'method', 'allocate'];
/** BRAIN's minimum: a scope's points go to at least ten alphas. */
const MIN = 10;
/** At 500 points each (BRAIN's minimum allocation) out of 100,000, the most that can hold points. */
const MAX_ALLOC = Math.floor(100_000 / 500);

const short = (label: string) => label.replace('EQUITY·', '').replace(/·(\d)$/, ' · D$1');
const testDays = (o: OsmosisOptions) => {
  const m = o.methods.find((x) => x.kind === 'optimised2y');
  return m?.kind === 'optimised2y' ? m.test : 126;
};

function AllocationComparison({ comparison, candidate }: { comparison: OsmosisComparison; candidate: OsmosisMethodResult }) {
  const points = new Map(candidate.allocation?.points);
  const current = comparison.alphas.filter((alpha) => (alpha.currentPoints ?? 0) > 0);
  const proposed = comparison.alphas.filter((alpha) => (points.get(alpha.alphaId) ?? 0) > 0);
  const split = (items: OsmosisAlpha[]) => `${items.filter((alpha) => alpha.kind === 'REGULAR').length} / ${items.filter((alpha) => alpha.kind === 'SUPER').length}`;
  const format = (value: number | null | undefined) => value?.toFixed(3) ?? '—';
  return <Card className="mb-3 p-3">
    <h3 className="mb-1 text-sm font-semibold text-hi">Current book and method target</h3>
    <table className="w-full text-left text-xs">
      <thead><tr><th className="p-1.5">Metric</th><th className="p-1.5 text-right">Current</th><th className="p-1.5 text-right">Target</th></tr></thead>
      <tbody>{[
        ['Allocation points', fmtInt(comparison.currentTotal), fmtInt([...points.values()].reduce((sum, n) => sum + n, 0))],
        ['Regular / SuperAlpha', split(current), split(proposed)],
        ['Weighted inner correlation', format(comparison.currentInnerCorrelation), format(candidate.innerCorrelation)],
        ['Recent daily PnL Sharpe', format(comparison.currentRecentSharpe), format(candidate.recentSharpe)],
      ].map(([label, before, after]) => <tr key={label} className="border-t border-border"><td className="p-1.5">{label}</td><td className="p-1.5 text-right font-data">{before}</td><td className="p-1.5 text-right font-data">{after}</td></tr>)}</tbody>
    </table>
    <p className="mt-1 text-xs text-lo">PNL measures use the shared trading days available within each book. The dry run shows the changes allowed by the weekly limit.</p>
  </Card>;
}

/**
 * Osmosis in three steps. 1: the scope, and how many of its alphas should get points (you choose; it
 * need not be all of them). 2: the method; the two-year optimiser (weights fitted on two years of
 * daily PnL, kept only if they beat equal risk on held-out test periods, walked forward) is the main one and is
 * picked first, any other can be chosen. 3: review the exact changes, apply them and verify the result.
 */
export function OsmosisFlow({
  scopes,
  scope,
  onScope,
  options,
  onOptions,
  onChanged,
}: {
  scopes: OsmosisScope[];
  scope: OsmosisScope | null;
  onScope: (s: OsmosisScope) => void;
  options: OsmosisOptions;
  onOptions: (o: OsmosisOptions) => void;
  onChanged: () => void;
}) {
  const [step, setStep] = useStep('portfolio.osmosis', STEPS);
  // Regular alphas are the allocation; SuperAlphas only when you include them.
  const includeSuper = !!options.includeSuper || !!options.novemberReview;
  const usable = scope ? scope.regularWithPnl + (includeSuper ? scope.superWithPnl : 0) : 0;
  const [live, setLive] = useState<OsmosisAlpha[] | null>(null);
  useEffect(() => {
    setLive(null);
    if (scope) api.osmosisAlphas(scope.scope).then(setLive).catch(() => setLive([]));
  }, [scope?.label, scope?.withPnl, scope?.alphas]);
  const [wanted, setWanted] = useRemembered<Record<string, number>>('portfolio.osmosis.count', {});
  // The most that can each clear 500 points. The default is "let the system decide": it allocates
  // to all that pass its filters (good out-of-sample first, correlation capped), up to this.
  const cap = scope ? Math.min(usable, MAX_ALLOC) : MIN;
  const count = scope ? Math.min(cap, Math.max(MIN, wanted[scope.label] ?? cap)) : MIN;
  const [view, setView] = useState<OsmosisView | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [explain, setExplain] = useState(false);
  const [rules, setRules] = useState(false);
  const [plan, setPlan] = useState<{ id: string; report: OsmosisApplyReport | null } | null>(null);
  const [poolReview, setPoolReview] = useState<{ scope: string; count: number | null; eligible?: number; missing?: number; evidence: string }[]>([]);

  // A new scope or a new count starts the later steps again.
  useEffect(() => {
    setView(null);
    setSelected(null);
    setPlan(null);
  }, [scope?.label, count, options]);

  const withCount: OsmosisOptions = useMemo(() => ({ ...options, constraints: { ...options.constraints, maxAlphas: count < cap ? count : null } }), [options, count, cap]);
  const c = view && scope && view.comparison.label === scope.label ? view.comparison : null;
  const main = c ? c.results.findIndex((r) => r.method.kind === 'optimised2y') : -1;
  const chosen = c && selected != null ? c.results[selected] : null;

  async function reviewPool() {
    setPoolReview([]);
    setBusy('pool');
    try {
      for (const target of scopes) {
        try {
          const { comparison } = await api.osmosisCompare(target.scope, withCount, false);
          const result = comparison.results[0];
          setPoolReview((rows) => [...rows, {
            scope: target.label,
            count: result?.allocation?.points.length ?? null,
            eligible: comparison.novemberScreen?.eligible,
            missing: comparison.missingPnl.length,
            evidence: result?.error ?? comparison.why.join(' '),
          }]);
        } catch (e) {
          setPoolReview((rows) => [...rows, { scope: target.label, count: null, evidence: errorMessage(e) }]);
        }
      }
    } finally {
      setBusy(null);
    }
  }

  async function compare() {
    if (!scope) return;
    setBusy('compare');
    try {
      const v = await api.osmosisCompare(scope.scope, withCount, explain);
      setPlan(null);
      setView(v);
      const opt = v.comparison.results.findIndex((r) => r.method.kind === 'optimised2y' && r.allocation);
      setSelected(opt >= 0 ? opt : v.comparison.recommended);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function saveAndDryRun() {
    if (!scope || selected == null) return;
    setBusy('save');
    try {
      const id = plan?.id ?? (await api.osmosisSavePlan(scope.scope, selected, withCount));
      const report = await api.osmosisApply(id, true);
      setPlan({ id, report });
      onChanged();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function apply() {
    if (!plan) return;
    setBusy('apply');
    try {
      const r = await api.osmosisApply(plan.id, false);
      setPlan({ id: plan.id, report: r });
      if (r.failed.length) toast.error(`${r.failed.length} update(s) failed; apply again to finish`);
      else toast.success(`Verified ${fmtInt(r.totalAfter)} points on BRAIN`);
    } catch (e) {
      setPlan({ id: plan.id, report: null });
      toast.error(errorMessage(e));
    } finally {
      onChanged();
      setBusy(null);
    }
  }

  const go = (id: StepId) => {
    setStep(id);
  };
  const tooFew = scope != null && (options.novemberReview ? scope.alphas : usable) < MIN;

  return (
    <Stepper
      fill
      current={step}
      onChange={(id) => go(id as StepId)}
      steps={[
        { id: 'count', title: 'Scope & how many', summary: scope ? `${short(scope.label)} · ${options.novemberReview ? `${scope.alphas} live` : `${count} of ${usable}`}` : 'pick a scope', done: !!scope && !tooFew },
        { id: 'method', title: 'Method', summary: chosen ? chosen.label : options.novemberReview ? 'November review' : 'two-year optimiser first', disabled: !scope || tooFew, done: chosen?.allocation != null },
        { id: 'allocate', title: 'Review & apply', summary: plan?.report?.verified ? 'verified' : plan ? 'review saved' : 'save, dry-run, apply', disabled: !chosen?.allocation },
      ]}
    >
      <div className="flex h-full min-h-0 flex-col gap-3">
        {step === 'count' ? (
          <>
            <div className="min-h-0 flex-1 overflow-y-auto">
              <Card className="mb-3 grid gap-2 p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div><h3 className="font-semibold text-hi">November allocation review</h3><p className="text-xs text-lo">Ranks eligible OS results by margin, return and low turnover. Targets the smallest diversified roster the scope can allocate.</p></div>
                  <Button size="sm" variant="outline" loading={busy === 'pool'} disabled={busy !== null} onClick={() => void reviewPool()}>Evaluate all {scopes.length} scopes</Button>
                </div>
                {poolReview.length ? <div className="max-h-[35vh] overflow-auto"><table className="w-full text-left text-xs">
                  <thead className="sticky top-0"><tr><th className="p-1.5">Scope</th><th className="p-1.5">OS candidates</th><th className="p-1.5">Missing PnL</th><th className="p-1.5">Selected</th><th className="p-1.5">Evidence</th></tr></thead>
                  <tbody>{poolReview.map((row) => <tr key={row.scope} className="border-t border-border"><td className="whitespace-nowrap p-1.5 font-data">{short(row.scope)}</td><td className="p-1.5 font-data">{row.eligible ?? '—'}</td><td className="p-1.5 font-data">{row.missing ?? '—'}</td><td className="p-1.5 font-data">{row.count ?? '—'}</td><td className="p-1.5 text-md">{row.evidence}</td></tr>)}</tbody>
                </table></div> : null}
              </Card>
              <p className="mb-2 text-xs text-md">Osmosis allocates 100,000 points per region and delay.</p>
              <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-4" role="radiogroup" aria-label="Scope">
                {scopes.map((s) => {
                  const fill = Math.min(1, s.currentPoints / 100_000);
                  return (
                    <button
                      key={s.label}
                      type="button"
                      role="radio"
                      aria-checked={scope?.label === s.label}
                      onClick={() => onScope(s)}
                      className={cn('ah-focus-ring grid gap-1 border p-2.5 text-left', scope?.label === s.label ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
                    >
                      <span className="flex items-center justify-between gap-2">
                        <span className="truncate font-data text-sm text-hi">{short(s.label)}</span>
                        {s.withPnl < s.alphas ? <Badge variant="gold">{s.alphas - s.withPnl} without PnL</Badge> : null}
                      </span>
                      <span className="text-[11px] text-lo">
                        {s.regular} regular{s.supers ? ` · ${s.supers} super` : ''} live · {fmtInt(s.currentPoints)} points held
                      </span>
                      <span className="block h-1 bg-s2" aria-hidden="true">
                        <span className={cn('block h-full', fill >= 0.999 ? 'bg-success' : 'bg-gold')} style={{ width: `${fill * 100}%` }} />
                      </span>
                    </button>
                  );
                })}
              </div>
              {scope ? (
                <div className="mt-4 grid w-full min-w-0 gap-3">
                  <p className="text-xs text-md">
                    {short(scope.label)}: {scope.regular} live regular alpha(s), {scope.regularWithPnl} with daily PnL
                    {scope.supers ? `; ${scope.supers} live SuperAlpha(s), ${scope.superWithPnl} with daily PnL` : ''}. Regular alphas are the allocation{scope.supers ? (includeSuper ? '; SuperAlphas are included.' : '; SuperAlphas are left out unless you include them.') : '.'}
                  </p>
                  {scope.supers && !options.novemberReview ? (
                    <ToggleRow label={`Include the ${scope.supers} SuperAlpha(s) in the allocation`} checked={includeSuper} onChange={(e) => onOptions({ ...options, includeSuper: e.target.checked })} />
                  ) : null}
                  <MissingPnl scope={scope} live={live} includeSuper={includeSuper} />
                  <LiveAlphas live={live} includeSuper={includeSuper} />
                  {tooFew ? (
                    <Callout tone="gold" title="Too few alphas here">
                      {short(scope.label)} has {options.novemberReview ? scope.alphas : usable} {options.novemberReview ? 'live alphas' : 'live alphas with daily PnL'}. A roster needs at least {MIN}.
                    </Callout>
                  ) : options.novemberReview ? null : (
                    <Field label="At most how many alphas should hold points?" hint={`The system recommends the number: it allocates only to alphas with a good out-of-sample record (weak ones are left out), least correlated first, and at least 500 points each — so at most ${cap} here. Leave it at the recommended cap to let it decide, or lower it.`}>
                      <div className="flex flex-wrap items-center gap-2">
                        <Input
                          type="number"
                          className="w-24"
                          min={MIN}
                          max={cap}
                          value={count}
                          onChange={(e) => setWanted({ ...wanted, [scope.label]: Math.min(cap, Math.max(MIN, Math.round(Number(e.target.value)) || MIN)) })}
                        />
                        {[
                          [MIN, `${MIN} (minimum)`],
                          [Math.max(MIN, Math.ceil(cap / 2)), 'half'],
                          [cap, `recommended (up to ${cap})`],
                        ]
                          .filter(([n], i, a) => a.findIndex(([m]) => m === n) === i)
                          .map(([n, label]) => (
                            <Button key={label} size="sm" variant={count === n ? 'accent' : 'outline'} onClick={() => setWanted({ ...wanted, [scope.label]: Number(n) })}>
                              {label}
                            </Button>
                          ))}
                      </div>
                    </Field>
                  )}
                </div>
              ) : null}
            </div>
            <StepNav onNext={() => go('method')} nextDisabled={!scope || tooFew} hint={scope && !tooFew ? options.novemberReview ? 'The review chooses the compact roster' : `${count} of ${usable} eligible for review` : 'Pick a scope with at least ten alphas'} />
          </>
        ) : null}

        {step === 'method' && scope ? (
          <>
            <div className="flex shrink-0 flex-wrap items-center justify-between gap-2">
              <p className="text-xs text-md">
                {options.novemberReview ? 'Screen the scope using November OS and diversification rules, then evaluate an equal-point allocation.' : `Compare candidate allocations on the same scope and review their held-out evidence over ${testDays(options)} trading days.`}
              </p>
              <div className="flex items-center gap-2">
                {!options.novemberReview ? <Button size="sm" variant="ghost" onClick={() => setRules(true)}>
                  <Settings2 className="h-3.5 w-3.5" aria-hidden="true" /> Rules
                </Button> : null}
                <Button size="sm" variant={c ? 'outline' : 'accent'} loading={busy === 'compare'} onClick={compare}>
                  <Scale className="h-3.5 w-3.5" aria-hidden="true" /> {options.novemberReview ? 'Evaluate scope' : c ? 'Compare again' : `Compare for ${count} alphas`}
                </Button>
              </div>
            </div>
            <div className="grid min-h-0 flex-1 gap-3 xl:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
              <div className="min-h-0 overflow-y-auto">
                {c ? (
                  <>
                    <MethodCards results={c.results} recommended={c.recommended} selected={selected} onSelect={(index) => { setSelected(index); setPlan(null); }} />
                    {main >= 0 && c.results[main].allocation?.diagnostics.accepted === false ? (
                      <Callout tone="gold" className="mt-3">The two-year optimiser did not beat equal risk on the test period this week, so its weights fall back to equal risk. You may still use it, or pick the recommended method.</Callout>
                    ) : null}
                    <ul className="mt-3 grid gap-1 text-xs text-md">
                      {c.why.map((w) => (
                        <li key={w} className="flex gap-2"><span className="text-accent-ink">·</span>{w}</li>
                      ))}
                    </ul>
                    {view?.explanation ? (
                      <div className="mt-3 border-l-2 border-accent pl-3">
                        <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-accent-ink">Team Principal · {view.explainedBy}</p>
                        <p className="mt-1 whitespace-pre-wrap text-xs leading-relaxed text-md">{view.explanation}</p>
                      </div>
                    ) : null}
                  </>
                ) : (
                  <p className="text-sm text-md">{options.novemberReview ? 'Evaluate the scope to see the proposed roster and stress results.' : `Evaluate the available methods with up to ${count} alphas.`}</p>
                )}
              </div>
              <div className="min-h-0 overflow-y-auto">
                {chosen?.allocation ? (
                  <>
                    {c ? <AllocationComparison comparison={c} candidate={chosen} /> : null}
                    <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{chosen.label} · points (bar) against now (marker)</p>
                    <AllocationBars r={chosen} current={new Map(c?.alphas.map((a) => [a.alphaId, a.currentPoints ?? 0]) ?? [])} />
                    <ContributionTable result={chosen} />
                    {chosen.allocation.diagnostics.notes.map((n) => <p key={n} className="mt-2 text-xs text-lo">{n}</p>)}
                    {chosen.allocation.diagnostics.excluded.length ? <p className="mt-2 text-xs text-lo">{chosen.allocation.diagnostics.excluded.length} left out (the method's lowest weights, or failing the filters).</p> : null}
                  </>
                ) : chosen?.error ? (
                  <Callout tone="danger" title={`${chosen.label} could not allocate`}>{chosen.error}</Callout>
                ) : null}
              </div>
            </div>
            <StepNav onBack={() => go('count')} onNext={() => go('allocate')} nextDisabled={!chosen?.allocation} hint={chosen?.allocation ? `${chosen.allocation.points.length} alphas with ${chosen.label}` : 'Compare, then pick a method'} />
          </>
        ) : null}

        {step === 'allocate' && scope && chosen?.allocation ? (
          <>
            <div className="grid min-h-0 flex-1 gap-3 xl:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
              <div className="min-h-0 overflow-y-auto">
                {c ? <AllocationComparison comparison={c} candidate={chosen} /> : null}
                <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">
                  {chosen.label} · {chosen.allocation.points.length} alphas · next lock {c?.nextLock}
                </p>
                <p className="mb-2 text-xs text-lo">{options.novemberReview ? 'The dry run shows all changes required by the new roster.' : 'Method target before applying the weekly change limit.'}</p>
                <AllocationBars r={chosen} current={new Map(c?.alphas.map((a) => [a.alphaId, a.currentPoints ?? 0]) ?? [])} />
              </div>
              <div className="min-h-0 overflow-y-auto">
                {plan?.report ? (
                  <ReportSummary r={plan.report} />
                ) : (
                  <p className="text-sm text-md">Save the plan and dry-run it: the scope's points are read from BRAIN again and every change is listed before anything is sent.</p>
                )}
              </div>
            </div>
            <StepNav onBack={() => go('method')} hint={plan?.report?.verified ? 'Verified on BRAIN' : plan?.report?.dryRun ? 'Dry run ready. Apply after reviewing the changes.' : undefined}>
              <Button size="sm" variant="outline" loading={busy === 'save'} disabled={busy !== null} onClick={saveAndDryRun}>
                {plan ? 'Dry run again' : 'Save plan & dry run'}
              </Button>
              <Button size="sm" variant="fire" loading={busy === 'apply'} disabled={busy !== null || (!plan?.report?.dryRun && !plan?.report?.failed.length)} title={plan ? undefined : 'Dry-run first'} onClick={apply}>
                <Flame className="h-3.5 w-3.5" aria-hidden="true" /> Apply on BRAIN
              </Button>
            </StepNav>
          </>
        ) : null}
      </div>

      <Drawer
        open={rules}
        onClose={() => setRules(false)}
        title="Allocation rules"
        subtitle="Exactly 100,000 points per scope, at least ten alphas"
        footer={
          <div className="flex justify-end">
            <Button size="sm" variant="accent" onClick={() => setRules(false)}>Done</Button>
          </div>
        }
      >
        <div className="grid grid-cols-2 gap-3">
          <Field label="Max weight / alpha %">
            <Input type="number" min={5} max={100} value={Math.round(options.constraints.maxWeight * 100)} onChange={(e) => onOptions({ ...options, constraints: { ...options.constraints, maxWeight: Math.min(1, Math.max(0.05, Number(e.target.value) / 100)) } })} />
          </Field>
          <Field label="Max moved / week %">
            <Input type="number" min={0} max={100} value={Math.round(options.maxChange * 100)} onChange={(e) => onOptions({ ...options, maxChange: Math.min(1, Math.max(0, Number(e.target.value) / 100)) })} />
          </Field>
          <Field label="Test days (held out)" className="col-span-2" hint="The optimiser's weights must beat equal risk over these last days, which they were not fitted on.">
            <Input
              type="number"
              min={21}
              max={252}
              value={testDays(options)}
              onChange={(e) => {
                const test = Math.min(252, Math.max(21, Math.round(Number(e.target.value)) || 126));
                const fix = (m: OsmosisOptions['methods'][number]): OsmosisOptions['methods'][number] => (m.kind === 'optimised2y' ? { ...m, test } : m.kind === 'blend' ? { ...m, methods: m.methods.map(fix) } : m);
                onOptions({ ...options, methods: options.methods.map(fix) });
              }}
            />
          </Field>
          <ToggleRow className="col-span-2" label="Prune alphas that draw down together" checked={options.constraints.pruneDrawdownCorr != null} onChange={(e) => onOptions({ ...options, constraints: { ...options.constraints, pruneDrawdownCorr: e.target.checked ? 0.9 : null } })} />
          <ToggleRow className="col-span-2" label="Pick by tiers: out-of-sample quality first (Sharpe above 0, returns above turnover and drawdown), then in-sample, then the rest" checked={options.pick != null} onChange={(e) => onOptions({ ...options, pick: e.target.checked ? Math.max(10, count || 30) : null })} />
          {options.pick != null ? (
            <Field label="Alphas the tiered pick keeps" className="col-span-2">
              <Input type="number" min={10} max={500} value={options.pick} onChange={(e) => onOptions({ ...options, pick: Math.max(10, Math.min(500, Math.round(Number(e.target.value)) || 10)) })} />
            </Field>
          ) : null}
          <ToggleRow className="col-span-2" label="Correlation cap: no two alphas whose daily PnL correlates more than the cap (least correlated kept first)" checked={options.maxCorrelation != null} onChange={(e) => onOptions({ ...options, maxCorrelation: e.target.checked ? 0.7 : null })} />
          {options.maxCorrelation != null ? (
            <Field label="Correlation cap" className="col-span-2">
              <Input type="number" min={0.1} max={0.99} step={0.05} value={options.maxCorrelation} onChange={(e) => onOptions({ ...options, maxCorrelation: Math.max(0.1, Math.min(0.99, Number(e.target.value) || 0.7)) })} />
            </Field>
          ) : null}
          <Checkbox className="col-span-2 min-h-8" label={<span className="inline-flex items-center gap-1"><Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> Ask the Team Principal to explain the comparison</span>} checked={explain} onChange={(e) => setExplain(e.target.checked)} />
        </div>
      </Drawer>
    </Stepper>
  );
}

/**
 * The scope's live alphas without daily PnL, and how to fetch it: always for regular alphas and
 * SuperAlphas alike. Which of them the allocation uses is decided only by the allocation (Include
 * the SuperAlphas), never by what was fetched.
 */
function MissingPnl({ scope, live, includeSuper }: { scope: OsmosisScope; live: OsmosisAlpha[] | null; includeSuper: boolean }) {
  const missing = (live ?? []).filter((a) => !a.hasPnl);
  const supersMissing = missing.filter((a) => a.kind !== 'REGULAR').length;
  const s = scope.scope;
  async function fetchPnl() {
    try {
      await api.syncQueue({ job: 'pnl', limit: null, alphaIds: missing.map((a) => a.alphaId), scope: { instrumentType: s.instrumentType, region: s.region, delay: s.delay, universe: s.universe || null, status: 'ACTIVE' }, refresh: false });
      toast(`Fetching the daily PnL of ${missing.length} alpha(s) in ${short(scope.label)} in the background (Queue → Data); compare when it is done.`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  async function fetchRegion() {
    try {
      await api.syncQueue({ job: 'alphas', full: false, scope: { region: s.region }, set: 'submitted' });
      toast(`Fetching ${s.region}'s submitted alphas again, with the daily PnL of the live ones (Queue → Data).`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  return (
    <Callout tone={missing.length ? 'gold' : 'success'}>
      <span className="flex flex-wrap items-center justify-between gap-3">
        <span>
          {missing.length
            ? `${missing.length} live alpha(s) here have no daily PnL yet${supersMissing ? ` (${missing.length - supersMissing} regular, ${supersMissing} super)` : ''}: ${missing.map((a) => a.alphaId).slice(0, 8).join(', ')}${missing.length > 8 ? '…' : ''}. Fetching takes both types; ${includeSuper ? 'the allocation uses both' : 'the allocation uses the regular ones unless you include the SuperAlphas'}.`
            : `Every live alpha in ${short(scope.label)}, regular and super, has its daily PnL. Fetch the region again after submitting new alphas.`}
        </span>
        <span className="flex flex-wrap gap-2">
          {missing.length ? (
            <Button size="sm" variant="outline" onClick={fetchPnl}>
              <LineChart className="h-3.5 w-3.5" aria-hidden="true" /> Fetch their PnL
            </Button>
          ) : null}
          <Button size="sm" variant="ghost" onClick={fetchRegion} title={`Your submitted alphas in ${s.region} (live and decommissioned), with the daily PnL of the live ones`}>
            <Download className="h-3.5 w-3.5" aria-hidden="true" /> Fetch {s.region}&apos;s alphas
          </Button>
        </span>
      </span>
    </Callout>
  );
}

/** Every live alpha of the scope: its type, whether it has daily PnL, and the points it holds. */
function LiveAlphas({ live, includeSuper }: { live: OsmosisAlpha[] | null; includeSuper: boolean }) {
  if (!live?.length) return null;
  return (
    <details className="border border-border">
      <summary className="cursor-pointer px-3 py-2 text-xs text-md">
        The {live.length} live alpha(s) here: {live.filter((a) => a.kind === 'REGULAR').length} regular, {live.filter((a) => a.kind === 'SUPER').length} super · {live.filter((a) => a.hasPnl).length} with daily PnL
      </summary>
      <div className="max-h-56 overflow-y-auto border-t border-border">
        <table className="w-full table-fixed border-collapse text-xs">
          <thead className="sticky top-0 bg-s2 text-left text-[10px] uppercase tracking-widest text-lo">
            <tr>
              <th className="px-2 py-1">Alpha</th>
              <th className="w-20 px-2 py-1">Type</th>
              <th className="w-24 px-2 py-1">Daily PnL</th>
              <th className="w-20 px-2 py-1 text-right">Sharpe</th>
              <th className="w-24 px-2 py-1 text-right">Points</th>
            </tr>
          </thead>
          <tbody>
            {live.map((a) => {
              const allocated = includeSuper || a.kind === 'REGULAR';
              return (
                <tr key={a.alphaId} className={cn('border-t border-border', !allocated && 'text-lo')}>
                  <td className="truncate px-2 py-1 font-data">{a.alphaId}</td>
                  <td className="px-2 py-1">{a.kind === 'SUPER' ? <Badge variant="accent">super</Badge> : 'regular'}</td>
                  <td className={cn('px-2 py-1', a.hasPnl ? 'text-success-ink' : 'text-gold-ink')}>{a.hasPnl ? 'fetched' : 'missing'}</td>
                  <td className="px-2 py-1 text-right font-data">{a.sharpe?.toFixed(2) ?? '—'}</td>
                  <td className="px-2 py-1 text-right font-data">{a.currentPoints ? fmtInt(a.currentPoints) : '—'}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </details>
  );
}

export function ReportSummary({ r }: { r: OsmosisApplyReport }) {
  return (
    <div className="grid gap-2 text-xs">
      {!r.refreshed ? <Callout tone="gold">Could not re-read the scope's points from BRAIN; this uses your last fetch.</Callout> : null}
      <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{r.dryRun ? 'Dry run' : r.verified ? 'Verified allocation' : 'Allocation incomplete'}</p>
      <ul className="grid gap-1 text-md">
        <li>{r.holding.length} alpha(s) held points at review. Decreases are applied before increases.</li>
        <li>{r.changes.length} change(s), {r.unchanged} unchanged{r.othersHolding.length ? `, ${r.othersHolding.length} outside the plan left at None` : ''}.</li>
        <li className={r.totalAfter === 100_000 ? 'text-success-ink' : 'text-gold-ink'}>{fmtInt(r.totalAfter)} points afterwards.</li>
        {!r.dryRun ? <li className={r.failed.length ? 'text-danger-ink' : 'text-success-ink'}>{r.completedWrites ?? r.patched} writes confirmed{r.verified ? ' · final holdings verified' : ' · final holdings pending verification'}.</li> : null}
      </ul>
      {r.changes.length ? <ul aria-label="Point changes" className="grid max-h-64 gap-1 overflow-y-auto border-y border-border py-2 font-data">
        {r.changes.map(([id, before, after]) => <li key={id} className="flex justify-between gap-2"><span>{id}</span><span>{fmtInt(before)} → {after ? fmtInt(after) : 'None'}</span></li>)}
      </ul> : null}
      {r.failed.map(([id, e]) => <p key={id} className="break-words text-danger-ink">{id}: {e}</p>)}
    </div>
  );
}
