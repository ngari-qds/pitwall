import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect } from '@pitwall/ui';
import { api, errorMessage, inTauri, type AlphaRow, type Comparison, type Series } from '../ipc';
import type { EvidenceRequest, runEvidence } from '../lib/researchEvidence.worker';
import { DAY_MS, fmtDay } from '../lib/series';

const num = (value: number | null | undefined) => value == null ? '—' : Number(value.toPrecision(5)).toLocaleString(undefined, { maximumFractionDigits: 6 });
const pct = (value: number | null | undefined) => value == null ? '—' : `${num(value * 100)}%`;
type Structure = { settings?: Record<string, unknown>; fields: string[]; datasets: string[] };

function MatchedCurve({ curve }: { curve: ReturnType<typeof runEvidence>['pair']['curve'] }) {
  if (curve.length < 2) return null;
  const values = curve.flatMap((p) => p.candidate == null ? [p.original] : [p.original, p.candidate]);
  const lo = Math.min(0, ...values), hi = Math.max(0, ...values);
  const x = (day: number) => 8 + 404 * (day - curve[0].day) / Math.max(1, curve.at(-1)!.day - curve[0].day);
  const y = (v: number) => 8 + 104 * (hi - v) / (hi - lo || 1);
  const line = (key: 'original' | 'candidate') => curve.flatMap((p) => p[key] == null ? [] : [`${x(p.day)},${y(p[key])}`]).join(' ');
  return <figure className="rounded-sm border border-border">
    <svg viewBox="0 0 420 120" className="h-36 w-full" role="img" aria-label="Cumulative P&L on matched dates, original and candidate">
      <path d={`M8 ${y(0)} H412`} className="stroke-[rgb(var(--twc-border-hi))]" strokeDasharray="2 3" />
      <polyline points={line('original')} fill="none" strokeWidth="1.8" className="stroke-accent" />
      <polyline points={line('candidate')} fill="none" strokeWidth="1.8" className="stroke-gold" />
    </svg>
    <figcaption className="flex flex-wrap gap-2 border-t border-border p-1.5 text-xs"><span className="text-accent-ink">Original {num(curve.at(-1)?.original)}</span><span className="text-gold-ink">Candidate {num(curve.at(-1)?.candidate)}</span></figcaption>
  </figure>;
}

export function ExperimentEvidence({ original = '', candidate = '', compact = false }: { original?: string; candidate?: string; compact?: boolean }) {
  const [base, setBase] = useState(original);
  const [variant, setVariant] = useState(candidate);
  const [factor, setFactor] = useState('');
  const [book, setBook] = useState('');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [units, setUnits] = useState(false);
  const [busy, setBusy] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [fetchNote, setFetchNote] = useState('');
  const [error, setError] = useState('');
  const [choices, setChoices] = useState<AlphaRow[]>();
  const [browsing, setBrowsing] = useState(false);
  const [data, setData] = useState<{ result: ReturnType<typeof runEvidence>; metadata: Comparison; missing: string[]; structure: Structure[]; bookScopeValid: boolean; comparableUnits: boolean }>();
  const worker = useRef<Worker | null>(null);
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; worker.current?.terminate(); }; }, []);

  async function compare() {
    setBusy(true); setError(''); setData(undefined);
    try {
      const primary = [base.trim(), variant.trim()].filter(Boolean);
      const reference = [...new Set(book.trim().split(/[\s,]+/).filter(Boolean))].filter((id) => !primary.includes(id));
      if (!primary.length || new Set(primary).size !== primary.length) throw new Error('Enter distinct alpha IDs.');
      const factors = [...new Set(factor.trim().split(/[\s,]+/).filter(Boolean))];
      if (factors.length > 4) throw new Error('Use up to four factor proxies.');
      if (factors.some((id) => primary.includes(id))) throw new Error('Choose a separate factor alpha.');
      if (reference.length && primary.length < 2) throw new Error('A shadow comparison needs original and replacement alphas.');
      if (from && to && from > to) throw new Error('The start date must be before the end date.');
      const ids = [...primary, ...factors, ...reference];
      if (ids.length > 12) throw new Error('Use up to 12 alpha series per comparison.');
      const [metadata, series, structure] = await Promise.all([
        api.alphasCompare(ids),
        inTauri ? invoke<(Series | null)[]>('research_daily_pnl', { alphaIds: ids }) : Promise.all(ids.map((id) => api.alphaPnl(id))),
        inTauri ? invoke<Structure[]>('research_alpha_structure', { alphaIds: primary }) : Promise.resolve([]),
      ]);
      if (!mounted.current) return;
      const missing = ids.filter((_, i) => !series[i]);
      const required = series.slice(0, primary.length);
      const pair = required.every((s) => s !== null) ? required as Series[] : [];
      const validReferences = series.slice(primary.length + factors.length);
      const alphaRows = new Map(metadata.alphas.map(({ alpha }) => [alpha.alphaId, alpha]));
      const baseline = alphaRows.get(primary[0]);
      const bookScopeValid = [...primary, ...reference].every((id) => {
        const row = alphaRows.get(id);
        return baseline?.region != null && baseline.delay != null && row?.region === baseline.region && row.delay === baseline.delay;
      });
      const request: EvidenceRequest = {
        pair, factors: series.slice(primary.length, primary.length + factors.length).every((s) => s !== null)
          ? series.slice(primary.length, primary.length + factors.length) as Series[] : [],
        book: bookScopeValid && validReferences.every((s) => s !== null) ? validReferences as Series[] : [], comparableUnits: units,
        from: from ? Date.parse(from) / DAY_MS : undefined,
        to: to ? Date.parse(to) / DAY_MS : undefined,
      };
      const job = new Worker(new URL('../lib/researchEvidence.worker.ts', import.meta.url), { type: 'module' });
      worker.current = job;
      job.onmessage = (event: MessageEvent<ReturnType<typeof runEvidence>>) => {
        job.terminate(); setBusy(false); setData({ result: event.data, metadata, missing, structure, bookScopeValid, comparableUnits: units });
      };
      job.onerror = () => { job.terminate(); setBusy(false); setError('The evidence calculation could not finish.'); };
      job.postMessage(request);
    } catch (cause) { if (mounted.current) { setError(errorMessage(cause)); setBusy(false); } }
  }

  async function fetchPrimaryPnl() {
    const ids = [...new Set([base.trim(), variant.trim()].filter(Boolean))];
    if (!ids.length) return;
    setFetching(true); setError(''); setFetchNote('');
    try {
      await api.syncPnl(ids.length, ids);
      if (mounted.current) { setFetchNote('Fetch finished. The comparison shows which direct daily series are available.'); await compare(); }
    } catch (cause) { if (mounted.current) setError(errorMessage(cause)); }
    finally { if (mounted.current) setFetching(false); }
  }

  const p = data?.result.pair;
  const f = data?.result.factor;
  const s = data?.result.shadow;
  const left = data?.structure[0], right = data?.structure[1];
  const settingsDiff = left?.settings && right?.settings ? [...new Set([...Object.keys(left.settings), ...Object.keys(right.settings)])]
    .filter((key) => JSON.stringify(left.settings?.[key]) !== JSON.stringify(right.settings?.[key])) : null;
  return <div className="grid min-w-0 gap-2">
    <Card flat className="grid min-w-0 gap-2 p-3">
      <h3 className="font-semibold">Compare on the same dates</h3>
      <p className="text-xs text-md">See whether the candidate reduced dependence on the original and what changed in performance. Optional controls let you test a holdout, factor proxies, or a reference portfolio.</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" loading={browsing} disabled={browsing} onClick={async () => {
          setBrowsing(true);
          try { setChoices(await api.alphas({ order: 'newest', limit: 50 })); }
          catch (cause) { setError(errorMessage(cause)); }
          finally { setBrowsing(false); }
        }}>Browse recent saved runs</Button>
        <span className="text-xs text-md">Choose a baseline and a variant. Fetch daily P&amp;L if either run has gaps.</span>
      </div>
      {choices ? <div className="grid gap-2 sm:grid-cols-2">
        {([[base, setBase, 'Saved baseline'], [variant, setVariant, 'Saved variant']] as const).map(([value, select, label]) =>
          <Field label={label} key={label}><NativeSelect value={choices.some((row) => row.alphaId === value) ? value : ''} onChange={(e) => { select(e.target.value); setUnits(false); }}>
            <option value="">Choose a recent run</option>
            {choices.map((row) => <option key={row.alphaId} value={row.alphaId}>{row.name || row.alphaId} · {row.region} D{row.delay} · {row.universe}</option>)}
          </NativeSelect></Field>)}
        {choices.length === 0 ? <p className="text-xs text-md">Sync Alphas or complete a simulation first.</p> : null}
      </div> : null}
      <form className="grid min-w-0 items-end gap-2 sm:grid-cols-2" onSubmit={(e) => { e.preventDefault(); if (!busy) void compare(); }}>
        <Field label="Original alpha ID"><Input required value={base} onChange={(e) => { setBase(e.target.value); setUnits(false); }} /></Field>
        <Field label="Candidate alpha ID"><Input value={variant} onChange={(e) => { setVariant(e.target.value); setUnits(false); }} /></Field>
        <details className="col-span-full rounded-sm border border-border p-2"><summary className="cursor-pointer text-xs font-semibold">Optional holdout and portfolio controls</summary><div className="mt-2 grid min-w-0 gap-2 grid-cols-2">
        <Field label="Evaluation from"><Input type="date" value={from} onChange={(e) => setFrom(e.target.value)} /></Field>
        <Field label="Evaluation through"><Input type="date" value={to} onChange={(e) => setTo(e.target.value)} /></Field>
        <Field label="Factor proxy alpha IDs"><Input value={factor} onChange={(e) => setFactor(e.target.value)} placeholder="Up to four IDs" /></Field>
        <Field label="Reference book IDs"><Input value={book} onChange={(e) => { setBook(e.target.value); setUnits(false); }} placeholder="One or more IDs, separated by commas" /></Field>
        </div></details>
        <div className="col-span-full flex min-w-0 flex-wrap items-center justify-between gap-2">
          <Checkbox label="Same daily P&L units and scale" checked={units} onChange={(e) => setUnits(e.target.checked)} />
          <div className="flex flex-wrap gap-1.5">
            <Button type="button" size="sm" variant="outline" disabled={!base.trim() || busy || fetching} loading={fetching} onClick={() => void fetchPrimaryPnl()}>Fetch daily P&L</Button>
            <Button type="submit" size="sm" variant="accent" disabled={!base.trim() || fetching} loading={busy}>Compare runs</Button>
          </div>
        </div>
      </form>
      <p className="text-xs text-md">{inTauri ? 'Uses cached BRAIN daily-pnl. Use the evaluation dates to match your held-out window.' : 'Browser preview uses demo series.'}</p>
    </Card>
    {error ? <Callout tone="danger">{error}</Callout> : null}
    {fetchNote ? <p className="text-xs text-md" role="status">{fetchNote}</p> : null}
    {data?.missing.length ? <Callout tone="gold">Direct daily P&L is unavailable for {data.missing.join(', ')}.</Callout> : null}
    {data ? <div className={`grid min-w-0 items-start gap-2 ${compact ? '' : 'xl:grid-cols-2'}`}>
      <Card flat className="grid gap-2 p-3 text-xs">
        <h3 className="text-sm font-semibold">Matched sample</h3>
        {p?.start != null && p.end != null ? <><p>{fmtDay(p.start)} – {fmtDay(p.end)} · {p.n} common observations</p>
          {data.comparableUnits || p.metrics.length === 1 ? <MatchedCurve curve={p.curve} /> : null}
          <div className="flex flex-wrap gap-2">
            <Badge>Joint losses {pct(p.jointLoss)}</Badge><Badge>Downside ρ {num(p.downside)} · n={p.downsideN}</Badge>
            <Badge>Stress ρ {num(p.stress)} · n={p.stressN}</Badge><Badge>Calm ρ {num(p.calm)} · n={p.calmN}</Badge>
            <Badge>EW ρ {num(p.exponential)}</Badge><Badge>Distance ρ {num(p.distance)}</Badge>
          </div>
          <div className="grid grid-cols-4 gap-1">{p.lag.map((lag) => <div key={lag.offset} className="rounded-sm border border-border p-1" title={`${lag.n} observations`}><p className="text-md">Lag {lag.offset}</p>{num(lag.rho)}</div>)}</div>
          <p className="text-md">Positive lag pairs the original with a later candidate. Stress uses prior original P&L magnitude. Distance correlation uses up to 256 recent shared dates.</p>
          {p.interval ? <p>Paired daily change 95% interval [{num(p.interval.low)}, {num(p.interval.high)}] · moving blocks of {p.interval.block} observations.</p> : null}
          <details><summary className="cursor-pointer">Yearly matched performance</summary>{p.yearly.map((row) => <p key={row.year}>{row.year} · {row.original.observations} days · original Sharpe {num(row.original.sharpe)} · candidate {num(row.candidate?.sharpe)}</p>)}</details>
        </> : <p className="text-md">No comparable observations in this window.</p>}
      </Card>
      <Card flat className="grid min-w-0 gap-2 p-3 text-xs">
        <h3 className="text-sm font-semibold">Runs and trade-offs</h3>
        {data.metadata.alphas.slice(0, 2).map(({ alpha }, i) => <details key={alpha.alphaId} className="min-w-0 border-t border-border pt-2">
          <summary className="cursor-pointer">{alpha.alphaId} · matched Sharpe {num(p?.metrics[i]?.sharpe)} · saved turnover {pct(alpha.is?.turnover)}</summary>
          <p className="text-md">{alpha.region} D{alpha.delay} · {alpha.universe} · {alpha.neutralization} · {alpha.operatorCount ?? '—'} operators</p>
          <p>Saved drawdown {pct(alpha.is?.drawdown)} · saved fitness {num(alpha.is?.fitness)} · matched P&L drawdown {num(p?.metrics[i]?.drawdown)}</p>
          <p className="break-all font-data">{alpha.code ?? [alpha.selection, alpha.combo].filter(Boolean).join(' · ')}</p>
        </details>)}
        {f ? <><p>Walk-forward factor residuals on {f.n} dates · first factor β {num(f.beta)} · raw ρ {num(f.before)} · OLS {num(f.residualRho)} · robust {num(f.robustRho)}.</p><p>First principal component ρ {num(f.pcaBefore)} → {num(f.pcaAfter)}. Models use 126 prior matched observations and refit every 21.</p></> : null}
        {left && right ? <details><summary className="cursor-pointer">Settings and structural overlap</summary>
          {settingsDiff ? <p>Settings differences {settingsDiff.join(', ') || 'none'}</p> : <p>Complete saved settings unavailable.</p>}
          {settingsDiff?.map((key) => <p key={key} className="break-words">{key} · {JSON.stringify(left.settings?.[key]) ?? 'missing'} → {JSON.stringify(right.settings?.[key]) ?? 'missing'}</p>)}
          <p>Shared fields {left.fields.filter((field) => right.fields.includes(field)).join(', ') || 'none identified'}</p>
          <p>Shared datasets {left.datasets.filter((dataset) => right.datasets.includes(dataset)).join(', ') || 'none identified'}</p>
        </details> : null}
        {!data.bookScopeValid && book.trim() ? <p>Shadow weights require a reference book in the same region and delay.</p> : null}
        {s ? <p>Equal-weight shadow replacement on {s.n} dates · 25% diagonal shrinkage · volatility {num(s.original.volatility)} → {num(s.replacement.volatility)} · Sharpe {num(s.original.sharpe)} → {num(s.replacement.sharpe)}.</p> : null}
        {s ? <p>Signed correlation to the same reference book {num(s.originalRho)} → {num(s.replacementRho)}.</p> : null}
        {s?.cappedOriginal && s.cappedReplacement ? <p>Cluster-balanced shadow · volatility {num(s.cappedOriginal.volatility)} → {num(s.cappedReplacement.volatility)}. Signed ρ ≥ 0.50 on prior observations defines clusters. Shared cluster weights are capped at 50%.</p> : s ? <p>Cluster-balanced shadow needs at least 60 common observations before the evaluation and at least two clusters in both books.</p> : null}
        <p className="text-md">Holdings and trades need a separate authorized record. Factor alpha IDs are proxies. Shadow results do not change allocations.</p>
      </Card>
    </div> : null}
  </div>;
}
