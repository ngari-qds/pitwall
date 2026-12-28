import { useState } from 'react';
import toast from '../../lib/toast';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect, Tabs, cn } from '@pitwall/ui';
import { CheckCircle2, Search, ShieldCheck, XCircle } from 'lucide-react';
import { api, errorMessage, type OsmosisScope, type PowerPoolCandidate, type PowerPoolMarks, type PowerPoolPicked, type PowerPoolReview, type PowerPoolTagged } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { AlphaActions } from '../../components/AlphaActions';

export const DEFAULT_MARKS: PowerPoolMarks = { region: '', delay: null, maxTurnover: 0.2, minReturns: 0.08, maxDrawdown: 0.05, minSharpe: 1.25, minFitness: 1, turnoverToReturnsLow: 0.5, turnoverToReturnsHigh: 1.7, maxProdCorrelation: 0.5, maxPairwise: 0.3, singleField: false, includeSubmitted: true, count: 20, ordering: 'strongestFirst', requireOverlap: true };

const pct = (v: number | null) => (v == null ? '—' : `${(v * 100).toFixed(1)}%`);
const num = (v: number | null) => (v == null ? '—' : v.toFixed(2));

function Mark({ label, value, onChange, percent, step = 0.01 }: { label: string; value: number; onChange: (v: number) => void; percent?: boolean; step?: number }) {
  return (
    <label className="grid gap-1">
      <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</span>
      <Input type="number" step={percent ? 0.5 : step} className="h-8 w-24 text-xs" value={percent ? Math.round(value * 1000) / 10 : value} onChange={(e) => onChange(percent ? (Number(e.target.value) || 0) / 100 : Number(e.target.value) || 0)} aria-label={label} />
    </label>
  );
}

function Rows({ rows, kind }: { rows: PowerPoolCandidate[]; kind: 'picked' | 'correlated' | 'missed' }) {
  if (!rows.length) return <p className="p-3 text-xs text-lo">{kind === 'picked' ? 'None picked: loosen a mark, or fetch more alphas.' : 'None.'}</p>;
  return (
    <table className="w-full text-[11px]">
      <thead className="sticky top-0 bg-s2 text-left text-lo">
        <tr>
          <th className="px-2 py-1 font-normal">Alpha</th>
          <th className="px-2 py-1 text-right font-normal">Sharpe</th>
          <th className="px-2 py-1 text-right font-normal">Fitness</th>
          <th className="px-2 py-1 text-right font-normal">Turnover</th>
          <th className="px-2 py-1 text-right font-normal">Returns</th>
          <th className="px-2 py-1 text-right font-normal">Drawdown</th>
          <th className="px-2 py-1 text-right font-normal">Prod corr</th>
          <th className="px-2 py-1 font-normal">{kind === 'missed' ? 'Misses' : 'Max corr with picked'}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((c) => (
          <tr key={c.alphaId} className="border-t border-border">
            <td className="max-w-0 px-2 py-1">
              <span className="flex min-w-0 items-center gap-1">
                <span className="truncate font-data text-hi">{c.alphaId}</span>
                {c.submitted ? <Badge variant="neutral">submitted</Badge> : null}
                <AlphaActions alphaId={c.alphaId} expression={c.code} submit={!c.submitted} />
              </span>
              <span className="block truncate font-data text-lo" title={c.code ?? ''}>{c.code ?? c.name ?? ''}</span>
            </td>
            <td className="px-2 py-1 text-right font-data">{num(c.sharpe)}</td>
            <td className="px-2 py-1 text-right font-data">{num(c.fitness)}</td>
            <td className="px-2 py-1 text-right font-data">{pct(c.turnover)}</td>
            <td className="px-2 py-1 text-right font-data">{pct(c.returns)}</td>
            <td className="px-2 py-1 text-right font-data">{pct(c.drawdown)}</td>
            <td className="px-2 py-1 text-right font-data">{num(c.prodCorrelation)}</td>
            <td className="px-2 py-1 text-mid">
              {kind === 'missed' ? c.fails : <>{num(c.maxCorrelation)}{c.comparedWith ? <span className="block text-lo">{c.comparedWith} · {c.sharedDays} shared days</span> : null}</>}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** The review of the PowerPoolSelected-tagged alphas: each kept or recommended for untagging. */
function ReviewRows({ rows }: { rows: PowerPoolTagged[] }) {
  if (!rows.length) return <p className="p-3 text-xs text-lo">No alpha here carries the PowerPoolSelected tag. Tag your Power Pool alphas on BRAIN, then Refresh.</p>;
  return (
    <table className="w-full text-[11px]">
      <thead className="sticky top-0 bg-s2 text-left text-lo">
        <tr>
          <th className="px-2 py-1 font-normal">Alpha</th>
          <th className="px-2 py-1 text-right font-normal">Sharpe</th>
          <th className="px-2 py-1 text-right font-normal">Turnover</th>
          <th className="px-2 py-1 text-right font-normal">Returns</th>
          <th className="px-2 py-1 text-right font-normal">Drawdown</th>
          <th className="px-2 py-1 text-right font-normal">Prod corr</th>
          <th className="px-2 py-1 text-right font-normal" title="Highest daily-PnL correlation with another kept tagged alpha">Inner corr</th>
          <th className="px-2 py-1 font-normal">Recommendation</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((c) => (
          <tr key={c.alphaId} className="border-t border-border">
            <td className="max-w-0 px-2 py-1">
              <span className="flex min-w-0 items-center gap-1">
                <span className="truncate font-data text-hi">{c.alphaId}</span>
                {c.submitted ? <Badge variant="neutral">submitted</Badge> : null}
                <AlphaActions alphaId={c.alphaId} expression={c.code} submit={false} />
              </span>
              <span className="block truncate font-data text-lo" title={c.code ?? ''}>{c.code ?? c.name ?? ''}</span>
            </td>
            <td className="px-2 py-1 text-right font-data">{num(c.sharpe)}</td>
            <td className="px-2 py-1 text-right font-data">{pct(c.turnover)}</td>
            <td className="px-2 py-1 text-right font-data">{pct(c.returns)}</td>
            <td className="px-2 py-1 text-right font-data">{pct(c.drawdown)}</td>
            <td className="px-2 py-1 text-right font-data">{num(c.prodCorrelation)}</td>
            <td className="px-2 py-1 text-right font-data">{num(c.innerCorrelation)}</td>
            <td className="px-2 py-1">
              <span className="flex items-center gap-1.5">
                <Badge variant={c.recommend === 'keep' ? 'success' : 'gold'}>{c.recommend === 'keep' ? 'keep' : 'untag'}</Badge>
                <span className="truncate text-mid" title={c.reason}>{c.reason}</span>
              </span>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/**
 * The Power Pool picker: your regular alphas in a region that clear editable marks (low turnover,
 * high returns, low drawdown, turnover close to returns, a moderate, consistent record, a low
 * production correlation), then the ones least correlated with each other. Nothing is submitted.
 *
 * Review tagged: the same marks applied to your PowerPoolSelected-tagged alphas, recommending which
 * to keep and which to untag, and whether the region holds at least the target of 25.
 */
export function PowerPoolTab({ scope }: { scope: OsmosisScope | null }) {
  const [marks, setMarks] = useRemembered<PowerPoolMarks>('portfolio.powerpool.marks.v2', DEFAULT_MARKS);
  const [mode, setMode] = useRemembered<'pick' | 'review'>('portfolio.powerpool.mode', 'pick');
  const [picked, setPicked] = useState<PowerPoolPicked | null>(null);
  const [review, setReview] = useState<PowerPoolReview | null>(null);
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<'picked' | 'correlated' | 'missed'>('picked');
  const m = { ...DEFAULT_MARKS, ...marks };
  const set = (patch: Partial<PowerPoolMarks>) => setMarks({ ...m, ...patch });

  async function run() {
    setBusy(true);
    try {
      const req = { ...m, region: scope?.scope.region ?? m.region, delay: scope?.scope.delay ?? m.delay };
      if (mode === 'review') {
        setReview(await api.powerPoolReview(req));
      } else {
        setPicked(await api.powerPool(req));
        setTab('picked');
      }
    } catch (e) {
      toast.error(errorMessage(e), { id: 'powerpool' });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid h-full min-h-0 grid-rows-[auto_minmax(0,1fr)] gap-3">
      <Card className="flex flex-wrap items-end gap-3 p-3">
        <span className="min-w-0">
          <span className="block text-[10px] font-semibold uppercase tracking-widest text-lo">Region</span>
          <span className="block font-data text-xs text-hi">{scope?.label ?? 'every region'}</span>
        </span>
        <span className="inline-flex overflow-hidden rounded border border-border" role="radiogroup" aria-label="Power Pool mode">
          {([['pick', 'Pick', 'Find alphas that clear the marks and the selected correlation criteria'], ['review', 'Review tagged', 'Evaluate your PowerPoolSelected-tagged alphas: which to keep, which to untag, and whether you hold 25']] as const).map(([v, text, title]) => (
            <button key={v} type="button" role="radio" aria-checked={mode === v} title={title} onClick={() => setMode(v)} className={cn('px-2.5 py-1.5 font-body text-[11px] font-semibold uppercase tracking-widest', mode === v ? 'bg-accent/15 text-accent-ink' : 'text-lo hover:text-hi')}>{text}</button>
          ))}
        </span>
        <Mark label="Turnover ≤ %" value={m.maxTurnover} onChange={(v) => set({ maxTurnover: v })} percent />
        <Mark label="Returns ≥ %" value={m.minReturns} onChange={(v) => set({ minReturns: v })} percent />
        <Mark label="Drawdown ≤ %" value={m.maxDrawdown} onChange={(v) => set({ maxDrawdown: v })} percent />
        <Mark label="Sharpe ≥" value={m.minSharpe} onChange={(v) => set({ minSharpe: v })} step={0.05} />
        <Mark label="Fitness ≥" value={m.minFitness} onChange={(v) => set({ minFitness: v })} step={0.05} />
        <Mark label="Turnover ÷ returns from" value={m.turnoverToReturnsLow} onChange={(v) => set({ turnoverToReturnsLow: v })} step={0.1} />
        <Mark label="to" value={m.turnoverToReturnsHigh} onChange={(v) => set({ turnoverToReturnsHigh: v })} step={0.1} />
        <Mark label="Prod corr ≤" value={m.maxProdCorrelation} onChange={(v) => set({ maxProdCorrelation: v })} step={0.05} />
        <Mark label="Pairwise ≤" value={m.maxPairwise} onChange={(v) => set({ maxPairwise: v })} step={0.05} />
        <Mark label="How many" value={m.count} onChange={(v) => set({ count: Math.max(1, Math.round(v)) })} step={1} />
        <Checkbox checked={m.singleField} onChange={(e) => set({ singleField: e.target.checked })} label="One data field" />
        <Checkbox checked={m.includeSubmitted} onChange={(e) => set({ includeSubmitted: e.target.checked })} label="Submitted (active) too" />
        {mode === 'pick' ? <>
          <Field label="Selection order">
            <NativeSelect value={m.ordering} onChange={(e) => set({ ordering: e.target.value as PowerPoolMarks['ordering'] })}>
              <option value="strongestFirst">Strongest Sharpe first</option>
              <option value="lowestAverage">Lowest mean correlation</option>
              <option value="lowestWorstPair">Lowest worst-pair correlation</option>
            </NativeSelect>
          </Field>
          <Checkbox checked={m.requireOverlap} onChange={(e) => set({ requireOverlap: e.target.checked })} label="Require 60 shared PnL days per pair" />
        </> : null}
        <span className="ml-auto flex gap-2">
          <Button size="sm" variant="ghost" onClick={() => setMarks(DEFAULT_MARKS)}>Defaults</Button>
          <Button size="sm" loading={busy} onClick={run}>
            {mode === 'review' ? <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" /> : <Search className="h-3.5 w-3.5" aria-hidden="true" />} {mode === 'review' ? 'Review' : 'Pick'}
          </Button>
        </span>
      </Card>
      {mode === 'review' ? (
        <Card className="flex min-h-0 flex-col gap-2 p-3">
          {review ? (
            <div className="flex shrink-0 flex-wrap items-center gap-3 text-xs">
              <span className="flex items-center gap-1.5"><Badge variant={review.shortBy > 0 ? 'gold' : 'success'}>{review.keep} / {review.target} kept</Badge>{review.shortBy > 0 ? <span className="text-gold-ink">tag {review.shortBy} more</span> : <span className="text-success-ink">target met</span>}</span>
              {review.remove > 0 ? <Badge variant="neutral">{review.remove} to untag</Badge> : null}
              {review.meanInnerCorrelation != null ? <span className="text-lo" title="Mean pairwise correlation of the kept pool — lower is more diverse">mean inner corr {num(review.meanInnerCorrelation)}</span> : null}
            </div>
          ) : null}
          {review?.notes.map((n) => <Callout key={n} tone="gold" className="shrink-0 text-xs">{n}</Callout>)}
          <div className="min-h-0 flex-1 overflow-y-auto border border-border">
            {review ? <ReviewRows rows={review.alphas} /> : <p className="p-3 text-xs text-lo">Review your PowerPoolSelected-tagged alphas: which clear the marks and add something distinct (keep), and which to take the tag off (untag). Aim for at least 25 in every region. Nothing is changed on BRAIN.</p>}
          </div>
        </Card>
      ) : (
      <Card className="flex min-h-0 flex-col gap-2 p-3">
        {picked?.notes.map((n) => <Callout key={n} tone="gold" className="shrink-0 text-xs">{n}</Callout>)}
        <Tabs<'picked' | 'correlated' | 'missed'>
          className="shrink-0"
          value={tab}
          onChange={setTab}
          label="Power Pool"
          tabs={[
            { value: 'picked', label: 'Picked', icon: CheckCircle2, badge: picked ? <Badge variant="accent">{picked.picked.length}</Badge> : undefined },
            { value: 'correlated', label: 'Too correlated', badge: picked ? <Badge variant="neutral">{picked.correlated.length}</Badge> : undefined },
            { value: 'missed', label: 'Missed a mark', icon: XCircle, badge: picked ? <Badge variant="neutral">{picked.missed.length}</Badge> : undefined },
          ]}
        />
        <div className="min-h-0 flex-1 overflow-y-auto border border-border">
          {picked ? <Rows rows={picked[tab]} kind={tab} /> : <p className="p-3 text-xs text-lo">Build a shortlist from your synced alphas using the selected quality and correlation criteria.</p>}
        </div>
      </Card>
      )}
    </div>
  );
}
