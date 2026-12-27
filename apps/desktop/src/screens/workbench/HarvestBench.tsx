import { useState } from 'react';
import toast from 'react-hot-toast';
import { Badge, Button, Callout, Card, Input, cn } from '@pitwall/ui';
import { Copy, GitCompareArrows, Sprout, TriangleAlert } from 'lucide-react';
import { api, errorMessage, type HarvestItem } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { sendToDecorrelate } from '../../lib/workbenchDraft';

/** How long to wait between correlation checks, so BRAIN's correlation limit is never exceeded. */
const CORR_PACING_MS = 1500;

const SHAPE_LABEL: Record<HarvestItem['shape'], string> = {
  atom: 'atom',
  singleField: 'single field · single dataset',
  multi: 'several fields',
};

const fmt = (v: number | null | undefined, d = 2) => (v == null || !Number.isFinite(v) ? '—' : v.toFixed(d));

function actionLabel(a: HarvestItem['action']): { text: string; tone: 'good' | 'gold' | 'muted' } {
  switch (a.kind) {
    case 'fillPyramid':
      return { text: `Fill the ${a.category} pyramid (${a.have}/${a.target} this quarter)`, tone: 'good' };
    case 'decorrelate':
      return { text: a.reason, tone: 'gold' };
    case 'engineer':
      return { text: a.reason, tone: 'muted' };
    case 'submit':
      return { text: 'Clean and diverse — nothing to flag', tone: 'good' };
  }
}

/**
 * The harvest: the promising unsubmitted alphas BRAIN has (above the Sharpe and fitness
 * thresholds, never every one), understood by payload (fields, datasets, data categories, and
 * whether it is an atom or a single-field-single-dataset idea) and recommended — fill a pyramid,
 * decorrelate, or engineer wider. Correlation is checked one alpha at a time so BRAIN's correlation
 * limit is never exceeded. Your own Pitwall-simulated alphas stay marked.
 */
export function HarvestBench() {
  const [minSharpe, setMinSharpe] = useRemembered('workbench.harvest.minSharpe', 1.58);
  const [minFitness, setMinFitness] = useRemembered('workbench.harvest.minFitness', 1);
  const [limit, setLimit] = useRemembered('workbench.harvest.limit', 50);
  const [items, setItems] = useState<HarvestItem[] | null>(null);
  const [screened, setScreened] = useState<{ sharpe: number; fitness: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  async function harvest() {
    setBusy('harvest');
    setError(null);
    try {
      const got = await api.harvest(minSharpe, minFitness, Math.max(1, Math.min(500, Math.round(limit))));
      setItems(got);
      setScreened({ sharpe: minSharpe, fitness: minFitness });
      toast.success(got.length ? `${got.length} promising unsubmitted alpha(s)` : 'None above these thresholds yet', { id: 'harvest' });
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  function replace(updated: HarvestItem) {
    setItems((cur) => (cur ? cur.map((i) => (i.alphaId === updated.alphaId ? updated : i)) : cur));
  }

  async function checkOne(id: string) {
    const updated = await api.harvestCorrelation(id, minSharpe, minFitness);
    replace(updated);
  }

  async function checkSingle(id: string) {
    setBusy(id);
    try {
      await checkOne(id);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function checkAll() {
    if (!items) return;
    setBusy('correlations');
    try {
      const pending = items.filter((i) => i.selfCorrelation == null);
      let failed = 0;
      for (let k = 0; k < pending.length; k++) {
        try {
          await checkOne(pending[k].alphaId);
        } catch (e) {
          failed++;
          toast.error(`${pending[k].alphaId}: ${errorMessage(e)}`, { id: 'harvest-corr' });
        }
        // One at a time, spaced out, so BRAIN's correlation limit is never exceeded.
        if (k < pending.length - 1) await new Promise((r) => setTimeout(r, CORR_PACING_MS));
      }
      if (failed) toast.error(`${failed} correlation checks failed. Retry the outstanding checks.`, { id: 'harvest-corr' });
      else toast.success('Correlations checked', { id: 'harvest-corr' });
    } finally {
      setBusy(null);
    }
  }

  const unchecked = (items ?? []).filter((i) => i.selfCorrelation == null).length;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <Card className="shrink-0 p-3">
        <div className="flex flex-wrap items-end gap-3">
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Sharpe ≥</span>
            <Input className="h-8 w-20 text-xs" type="number" step={0.01} value={minSharpe} onChange={(e) => setMinSharpe(Number(e.target.value) || 0)} aria-label="Least Sharpe" />
          </label>
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Fitness ≥</span>
            <Input className="h-8 w-20 text-xs" type="number" step={0.05} value={minFitness} onChange={(e) => setMinFitness(Number(e.target.value) || 0)} aria-label="Least fitness" />
          </label>
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">At most</span>
            <Input className="h-8 w-20 text-xs" type="number" min={1} max={500} value={limit} onChange={(e) => setLimit(Math.max(1, Math.min(500, Math.round(Number(e.target.value) || 1))))} aria-label="How many at most" />
          </label>
          <Button variant="accent" className="h-8" disabled={busy !== null} loading={busy === 'harvest'} onClick={harvest}>
            <Sprout className="h-4 w-4" aria-hidden="true" /> Harvest
          </Button>
          {items && unchecked > 0 ? (
            <Button variant="outline" className="h-8" disabled={busy !== null} loading={busy === 'correlations'} onClick={checkAll} title="Checks run one at a time with a short pause">
              <GitCompareArrows className="h-4 w-4" aria-hidden="true" /> Check {unchecked} correlation{unchecked === 1 ? '' : 's'}
            </Button>
          ) : null}
          <p className="min-w-0 flex-1 text-[11px] text-lo">Only the promising unsubmitted alphas are fetched (above the thresholds), never every one. Your own Pitwall-simulated alphas are marked <span className="text-accent-ink">yours</span>.</p>
        </div>
      </Card>

      {error ? <Callout tone="gold" title="Harvest did not finish" role="alert">{error}{items ? ' The previous results are still shown below.' : ''}</Callout> : null}

      <div className="min-h-0 flex-1 overflow-y-auto">
        {!items ? (
          <Card className="p-5 text-sm text-lo">Harvest to see the promising unsubmitted alphas, understood and recommended.</Card>
        ) : !items.length ? (
          <Card className="p-5 text-sm text-lo">No unsubmitted alpha met Sharpe ≥ {fmt(screened?.sharpe)} and fitness ≥ {fmt(screened?.fitness)} in the last harvest. Adjust either threshold and run Harvest again.</Card>
        ) : (
          <ul className="grid gap-2">
            {items.map((i) => {
              const act = actionLabel(i.action);
              return (
                <li key={i.alphaId}>
                  <Card className="p-3">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-data text-xs font-semibold text-hi">{i.alphaId}</span>
                      {i.pitwall ? <Badge variant="accent">yours</Badge> : null}
                      <Badge>{SHAPE_LABEL[i.shape]}</Badge>
                      {i.categories.map((c) => <Badge key={c} variant="neutral">{c}</Badge>)}
                      <span className="ml-auto flex items-center gap-3 font-data text-[11px] text-md">
                        <span title="In-sample Sharpe">S {fmt(i.sharpe)}</span>
                        <span title="In-sample fitness">F {fmt(i.fitness)}</span>
                        <span title="Turnover">T {fmt(i.turnover)}</span>
                        {i.selfCorrelation != null ? <span title="Self-correlation with your book" className={cn(i.selfCorrelation > 0.7 ? 'text-gold-ink' : 'text-md')}>ρ {fmt(i.selfCorrelation)}</span> : null}
                      </span>
                    </div>
                    <p className="mt-1 break-all font-data text-[11px] text-md">{i.expression}</p>
                    <div className="mt-1.5 flex flex-wrap items-center gap-2">
                      <span className={cn('inline-flex items-center gap-1 text-[11px]', act.tone === 'good' ? 'text-good-ink' : act.tone === 'gold' ? 'text-gold-ink' : 'text-lo')}>
                        {act.tone === 'gold' ? <TriangleAlert className="h-3.5 w-3.5" aria-hidden="true" /> : null}{act.text}
                      </span>
                      <span className="ml-auto flex items-center gap-1.5">
                        {i.selfCorrelation == null ? (
                          <Button size="sm" variant="ghost" className="h-7 px-2" disabled={busy !== null} loading={busy === i.alphaId} onClick={() => checkSingle(i.alphaId)} title="Check this alpha's correlation with your book">
                            <GitCompareArrows className="h-3.5 w-3.5" aria-hidden="true" /> Correlation
                          </Button>
                        ) : null}
                        <Button size="sm" variant="ghost" className="h-7 px-2" onClick={() => sendToDecorrelate(i.alphaId)} title="Lower its correlation in the Decorrelate bench">
                          <GitCompareArrows className="h-3.5 w-3.5" aria-hidden="true" /> Decorrelate
                        </Button>
                        <Button size="sm" variant="ghost" className="h-7 px-2" onClick={() => { navigator.clipboard?.writeText(i.alphaId).then(() => toast.success('Alpha id copied')).catch(() => {}); }} title="Copy the alpha id">
                          <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                        </Button>
                      </span>
                    </div>
                  </Card>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </div>
  );
}
