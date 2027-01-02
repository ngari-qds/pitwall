import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ChevronDown } from 'lucide-react';
import { Badge, Button, Card, Callout, Checkbox } from '@pitwall/ui';
import { Drawer } from '../../components/Drawer';
import { api, errorMessage, inTauri, type CheckRow, type ManualRequest, type RepairPlan, type Series, type SimSettings } from '../../ipc';
import { openWorkspace } from '../../lib/intent';
import { fmtDay } from '../../lib/series';
import { stats } from '../../lib/researchEvidence';
import { isEnabled } from '../../lib/features';
import { openChinaLab } from '../../lib/workbenchDraft';

function TwoYearEvidence({ alphaId }: { alphaId: string }) {
  const [series, setSeries] = useState<Series | null>();
  useEffect(() => {
    let live = true;
    const load = inTauri ? invoke<(Series | null)[]>('research_daily_pnl', { alphaIds: [alphaId] }).then(([s]) => s) : api.alphaPnl(alphaId);
    void load.then((s) => { if (live) setSeries(s); }).catch(() => { if (live) setSeries(null); });
    return () => { live = false; };
  }, [alphaId]);
  const last = series?.days.at(-1);
  const cutoff = last == null ? null : last - 730;
  const periods = series && cutoff != null ? [
    { label: 'Last 730 calendar days', values: series.values.filter((_, i) => series.days[i] > cutoff) },
    { label: 'Earlier history', values: series.values.filter((_, i) => series.days[i] <= cutoff) },
  ] : [];
  return <Card flat className="grid gap-1 p-3 text-xs">
    <h3 className="text-sm font-semibold">Two-year Sharpe diagnosis</h3>
    {last != null ? <p>Daily series through {fmtDay(last)} · {series!.days.length} observations · {last - series!.days[0] + 1} calendar days spanned</p> : <p>{series === undefined ? 'Reading cached P&L…' : 'Direct daily P&L unavailable.'}</p>}
    {periods.map(({ label, values }) => {
      const performance = stats(values);
      return <p key={label}>{label} · {values.length} observations · Sharpe {performance.sharpe?.toFixed(2) ?? '—'} · {values.filter((v) => v === 0).length} zero days{values.length < 100 ? ' · sparse' : ''}</p>;
    })}
    <p className="text-md">This diagnostic uses cached observations. BRAIN reports its own check and threshold above.</p>
  </Card>;
}

export function RepairChecks({ alphaId, close, onWorkbench, onFields }: {
  alphaId: string;
  close: () => void;
  onWorkbench?: (expression: string, settings: SimSettings) => void;
  onFields?: () => void;
}) {
  const [plan, setPlan] = useState<RepairPlan | null>(null);
  const [error, setError] = useState('');
  const [copied, setCopied] = useState(false);
  const [checks, setChecks] = useState<CheckRow[]>([]);
  const [picked, setPicked] = useState<ManualRequest[]>([]);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [revision, setRevision] = useState(0);
  const [chinaAccess, setChinaAccess] = useState(false);
  const variantKey = (variant: ManualRequest) => JSON.stringify([variant.expression, variant.settings]);
  const choices = [...new Map((plan?.failures ?? []).flatMap((failure) => failure.variants).map(({ expression, settings }) => {
    const entry = { expression, settings, label: `Repair · ${alphaId}` };
    return [variantKey(entry), entry] as const;
  })).values()];
  useEffect(() => {
    let current = true;
    setPlan(null);
    setError('');
    setChecks([]);
    void api.repairPlan(alphaId).then(async (next) => {
      if (!current) return;
      setPlan(next);
      if (next.action === 'ineligible') return;
      const saved = await api.alphaChecks(alphaId);
      if (current) setChecks(saved);
    }).catch((cause) => { if (current) setError(errorMessage(cause)); });
    return () => { current = false; };
  }, [alphaId, revision]);
  useEffect(() => {
    if (plan?.action !== 'china' || !inTauri || !isEnabled('china-lab')) return;
    let active = true;
    void invoke<boolean>('china_lab_access').then((allowed) => { if (active) setChinaAccess(allowed); }).catch(() => undefined);
    return () => { active = false; };
  }, [plan?.action]);

  async function refresh() {
    setBusy(true); setError('');
    try { await api.submissionFetch(alphaId, 'checks'); setPicked([]); setRevision((r) => r + 1); }
    catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }

  async function simulate(requests = picked) {
    setBusy(true); setNotice(''); setError('');
    try {
      const result = await api.simQueue(requests, false);
      setNotice(`${result.filter((row) => !row.error && !row.reused).length} queued · ${result.filter((row) => row.reused).length} reused`);
      setError(result.flatMap((row) => row.error ? [row.error] : []).join(' · '));
      setPicked([]);
    } catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }
  if (!plan || plan.action === 'ineligible') return <Drawer open title="Repair submission checks" onClose={close}>
    {error ? <Callout tone="danger">{error}</Callout> : plan
      ? <Callout tone="gold">This alpha is outside the repair eligibility rules. Check the candidate criteria in Alpha Repair.</Callout>
      : <p role="status" className="text-sm text-md">Checking repair eligibility…</p>}
  </Drawer>;
  const savedIssues = checks.filter((check) => /^(FAIL|WARN|WARNING)$/i.test(check.result ?? ''));
  return <Drawer open title="Repair submission checks" subtitle={alphaId} onClose={close}>
    <div className="grid gap-2" data-pilot-alpha={alphaId}>
      {error ? <Callout tone="danger" title="Could not load checks">{error}</Callout> : null}
      {notice ? <Callout tone="accent">{notice}</Callout> : null}
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" disabled={busy || !plan || (plan.action != null && plan.action !== 'repair')} onClick={() => void refresh()}>Refresh submission checks</Button>
        <Button size="sm" variant="outline" onClick={() => { close(); openWorkspace('compare', alphaId); }}>Compare performance</Button>
        {choices.length ? <Button size="sm" variant="outline" disabled={busy} onClick={() => setPicked(picked.length === choices.length ? [] : choices)}>{picked.length === choices.length ? 'Clear selection' : `Select all ${choices.length}`}</Button> : null}
        {choices.length ? <Button size="sm" variant="accent" disabled={busy || !picked.length} onClick={() => void simulate()}>Queue {picked.length} selected</Button> : null}
      </div>
      {plan?.action === 'china' ? <Callout tone="gold">Compare the original and its inverse at identical settings before choosing a CHN sign repair.
        {chinaAccess ? <Button size="sm" variant="outline" onClick={() => { close(); openChinaLab(alphaId); }}>Open in China Factor Lab</Button> : null}
      </Callout> : null}
      {plan?.action === 'negate' ? <Callout tone="gold">Test the sign first. Inspect the resulting inverse as a separate alpha before running submission checks.
        {plan.signControl ? <Button size="sm" variant="accent" disabled={busy} onClick={() => void simulate([{ ...plan.signControl!, label: `Repair sign control · ${alphaId}` }])}>Queue inverse only</Button> : null}
      </Callout> : null}
      {plan.action === 'unverified' ? <Callout tone="gold">Repair requires a cached unsubmitted alpha or a run with potential, and a verified direction before submission checks.</Callout> : null}
      <p className="text-xs text-md">Compare performance checks whether a simulated repair improved the same dates as its original, and what it cost in turnover, drawdown or diversification.</p>
      {savedIssues.length > 0 && <Card flat className="grid gap-1 p-2">
        <h3 className="px-1 text-sm font-semibold">Failed checks and warnings</h3>
        {savedIssues.map((check) => <details key={check.name} className="group rounded-sm border border-border p-2 text-xs">
          <summary className="ah-focus-ring flex cursor-pointer list-none items-center justify-between gap-2 [&::-webkit-details-marker]:hidden">
            <span className="flex min-w-0 items-center gap-2"><ChevronDown className="h-3.5 w-3.5 shrink-0 -rotate-90 group-open:rotate-0" aria-hidden="true" /><strong>{check.name.replaceAll('_', ' ')}</strong></span>
            <Badge variant={check.result?.toUpperCase() === 'FAIL' ? 'danger' : 'gold'}>{check.result}</Badge>
          </summary>
          <p className="mt-2 border-t border-border pt-2 font-data">Measured {check.value?.toFixed(3) ?? 'Unavailable'} · BRAIN limit {check.limit?.toFixed(3) ?? 'Unavailable'}</p>
          <p className="mt-1 text-md">{plan.failures.find((failure) => failure.check.name === check.name)?.diagnosis ?? 'Use the saved result to guide the next simulation.'}</p>
        </details>)}
      </Card>}
      <details className="rounded-sm border border-border p-2 text-xs"><summary className="cursor-pointer">Saved BRAIN checks ({checks.length})</summary>
        {checks.length ? checks.map((check) => {
          const timestamp = check.fetchedAt < 1e12 ? check.fetchedAt * 1000 : check.fetchedAt;
          const old = Date.now() - timestamp > 7 * 86_400_000;
          return <p key={check.name} className="border-t border-border py-1"><strong>{check.name}</strong> · {check.result ?? 'Missing'}{old ? ' · Stale' : ''} · {check.value ?? '—'} / {check.limit ?? '—'} · {new Date(timestamp).toLocaleString()}</p>;
        }) : <p>Missing saved checks.</p>}
      </details>
      {plan ? <>
        {plan.failures.some(({ check }) => /(?:2_?YEAR|TWO_YEAR|2Y).*SHARPE|SHARPE.*(?:2_?YEAR|TWO_YEAR|2Y)/i.test(check.name)) ? <TwoYearEvidence key={alphaId} alphaId={alphaId} /> : null}
        <Card flat className="grid gap-1 p-3 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="font-semibold">PnL evidence</h3>
            <Button size="sm" variant="ghost" onClick={() => { void api.openInBrain(alphaId).catch((cause) => setError(errorMessage(cause))); }}>View on BRAIN</Button>
          </div>
          <p className="text-md">{plan.history.years.toFixed(1)} years · {plan.history.observations.toLocaleString()} observations</p>
          {plan.history.problem ? <p className="text-gold-ink">{plan.history.problem}</p> : null}
        </Card>
        {plan.inlineExpression ? <Card flat className="grid min-w-0 gap-2 p-3">
          <h3 className="text-sm font-semibold">Single expression</h3>
          <pre className="truncate font-data text-xs text-md" title={plan.inlineExpression}>{plan.inlineExpression}</pre>
          <div className="flex flex-wrap gap-1.5">
            <Button size="sm" variant="outline" onClick={() => {
              void navigator.clipboard.writeText(plan.inlineExpression!).then(() => setCopied(true)).catch(() => undefined);
            }}>{copied ? 'Copied' : 'Copy expression'}</Button>
            {onWorkbench && plan.settings ? <Button size="sm" variant="outline" onClick={() =>
              onWorkbench(plan.inlineExpression!, plan.settings!)}>Open in Workbench</Button> : null}
          </div>
        </Card> : null}
        {plan.failures.length ? <p className="text-xs text-lo">Compare each variant against the original with the same settings, then rerun the failed check on BRAIN.</p>
          : <p className="text-xs text-md">No repair variants are ready for this direction and check set.</p>}
        {plan.failures.map(({ check, diagnosis, variants, fieldResearch }) =>
          <Card key={check.name} flat className="grid min-w-0 gap-2 p-3">
            <div className="flex flex-wrap items-center justify-between gap-1">
              <h3 className="text-sm font-semibold">{check.name.replaceAll('_', ' ')}</h3><Badge variant={check.result === 'FAIL' ? 'danger' : 'gold'}>{check.result === 'FAIL' ? 'Fail' : 'Warning'}</Badge>
            </div>
            {check.value != null || check.limit != null ? <p className="font-data text-xs text-md">
              Measured {check.value?.toFixed(3) ?? '—'} · BRAIN limit {check.limit?.toFixed(3) ?? '—'}
            </p> : null}
            <p className="text-xs text-md">{diagnosis}</p>
            {variants.map((variant) => <div key={variant.name} className="grid min-w-0 gap-1 border-t border-border pt-2">
              <div className="flex flex-wrap items-center justify-between gap-1">
                <h4 className="text-xs font-semibold">{variant.name}</h4>
                {onWorkbench ? <Button size="sm" variant="outline" onClick={() => onWorkbench(variant.expression, variant.settings)}>Open variant</Button> : null}
              </div>
              <p className="text-xs text-lo">{variant.why}</p>
              <p className="truncate font-data text-[11px] text-md" title={variant.expression}>{variant.expression}</p>
              <Checkbox label="Select for simulation" checked={picked.some((item) => item.expression === variant.expression && JSON.stringify(item.settings) === JSON.stringify(variant.settings))} onChange={(e) => {
                const same = (item: ManualRequest) => item.expression === variant.expression && JSON.stringify(item.settings) === JSON.stringify(variant.settings);
                setPicked((list) => e.target.checked && !list.some(same) ? [...list, { expression: variant.expression, settings: variant.settings, label: `Repair · ${alphaId}` }] : e.target.checked ? list : list.filter((item) => !same(item)));
              }} />
            </div>)}
            {fieldResearch && onFields ? <Button size="sm" variant="ghost" className="justify-self-start" onClick={onFields}>Explore field and structure changes</Button> : null}
          </Card>)}
      </> : null}
    </div>
  </Drawer>;
}
