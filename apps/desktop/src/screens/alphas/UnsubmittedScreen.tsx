import { useState } from 'react';
import { Button, Card, Field, Input } from '@pitwall/ui';
import { Drawer } from '../../components/Drawer';
import { api, errorMessage, type AlphaFilter, type ScreenedAlpha } from '../../ipc';

const utcDay = (value: string) => value ? `${value}T00:00:00Z` : null;

export function UnsubmittedScreen({ scope, close, openAlpha }: {
  scope: Pick<AlphaFilter, 'region' | 'delay' | 'universe'>;
  close: () => void;
  openAlpha: (id: string) => void;
}) {
  const [from, setFrom] = useState(() => new Date(Date.now() - 30 * 86400_000).toISOString().slice(0, 10));
  const [before, setBefore] = useState('');
  const [sharpe, setSharpe] = useState('1.58');
  const [fitness, setFitness] = useState('1');
  const [turnover, setTurnover] = useState('70');
  const [rows, setRows] = useState<ScreenedAlpha[] | null>(null);
  const [busy, setBusy] = useState<'fetch' | 'screen' | null>(null);
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const marks = [sharpe, fitness, turnover];
  const valid = marks.every((mark) => mark.trim() && Number.isFinite(Number(mark)) && Number(mark) >= 0)
    && Number(turnover) <= 100;
  const usableDates = from && (!before || before > from);
  const currentScope = [scope.region, scope.delay == null ? null : `D${scope.delay}`, scope.universe].filter(Boolean).join(' · ');
  const run = async (action: 'fetch' | 'screen') => {
    setBusy(action);
    setError('');
    setMessage('');
    try {
      if (action === 'fetch') {
        await api.syncQueue({
          job: 'alphas', set: 'unsubmitted', full: false, scope, skipPnl: true,
          filter: { kind: 'REGULAR', createdFrom: utcDay(from), createdBefore: utcDay(before),
            minSharpe: Number(sharpe), minFitness: Number(fitness) },
        });
        setMessage('Fetch queued. Use Queue to check progress, pause, or resume from the last saved date window.');
      } else {
        setRows(await api.screenUnsubmitted({ ...scope, minSharpe: Number(sharpe),
          minFitness: Number(fitness), maxTurnover: Number(turnover) / 100 }));
      }
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(null);
    }
  };
  return <Drawer open onClose={close} title="Unsubmitted alpha screening" subtitle={currentScope || 'All regions and delays'}>
    <div className="grid gap-3">
      <Card flat className="grid gap-2 p-3">
        <div className="grid grid-cols-2 gap-2">
          <Field label="Created from (UTC)"><Input type="date" value={from} onChange={(e) => setFrom(e.target.value)} /></Field>
          <Field label="Created before (UTC)"><Input type="date" value={before} onChange={(e) => setBefore(e.target.value)} /></Field>
        </div>
        <p className="text-xs text-lo">Run large date ranges overnight. Fetches are paced and use saved date windows, with no daily PnL requests.</p>
        <div className="grid grid-cols-3 gap-2">
          <Field label="Min. Sharpe"><Input inputMode="decimal" value={sharpe} onChange={(e) => setSharpe(e.target.value)} /></Field>
          <Field label="Min. fitness"><Input inputMode="decimal" value={fitness} onChange={(e) => setFitness(e.target.value)} /></Field>
          <Field label="Max. turnover %"><Input inputMode="decimal" value={turnover} onChange={(e) => setTurnover(e.target.value)} /></Field>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" loading={busy === 'fetch'} disabled={!!busy || !valid || !usableDates} onClick={() => void run('fetch')}>Queue BRAIN fetch</Button>
          <Button size="sm" variant="accent" loading={busy === 'screen'} disabled={!!busy || !valid} onClick={() => void run('screen')}>Screen saved alphas</Button>
        </div>
        {message ? <p role="status" className="text-xs text-hi">{message}</p> : null}
        {error ? <p role="alert" className="text-xs text-danger-ink">{error}</p> : null}
      </Card>
      <p className="text-xs text-lo">Reviews up to 600 high-Sharpe regular alphas with passing saved checks and ranks them against datasets in up to 1,500 recent active alphas. Open a candidate to check fresh correlations or send it to Workbench.</p>
      {rows?.length === 0 ? <p className="text-xs text-md">No saved alphas met the metrics, check and dataset requirements.</p> : null}
      {rows?.map(({ alpha, datasets, newDatasets, recentDatasetUses }) => <Card key={alpha.alphaId} flat className="grid min-w-0 gap-1 p-2">
        <div className="flex flex-wrap items-center justify-between gap-1 text-xs">
          <span className="font-semibold">{alpha.name || alpha.alphaId} · {alpha.region} D{alpha.delay}</span>
          <Button size="sm" variant="outline" onClick={() => openAlpha(alpha.alphaId)}>Open alpha</Button>
        </div>
        <p className="truncate font-data text-xs text-lo" title={alpha.code ?? undefined}>{alpha.code}</p>
        <p className="text-xs text-md">Sharpe {alpha.is?.sharpe?.toFixed(2)} · Fitness {alpha.is?.fitness?.toFixed(2)} · Turnover {((alpha.is?.turnover ?? 0) * 100).toFixed(1)}%</p>
        <p className="break-words text-xs text-md">{datasets.join(', ')} · {newDatasets} new · {recentDatasetUses} recent uses</p>
      </Card>)}
    </div>
  </Drawer>;
}
