import { useState } from 'react';
import { openWorkspace } from '../../lib/intent';
import { Button, Card, Field, Input, NativeSelect } from '@pitwall/ui';
import { Drawer } from '../../components/Drawer';
import { api, errorMessage, type AlphaFilter, type AlphaRow, type UnsubmittedScreenResult } from '../../ipc';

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
  const [result, setResult] = useState<UnsubmittedScreenResult | null>(null);
  const [historyYears, setHistoryYears] = useState(6);
  const [needsRepair, setNeedsRepair] = useState(false);
  const [busy, setBusy] = useState<'fetch' | 'screen' | 'pnl' | 'browse' | null>(null);
  const [saved, setSaved] = useState<AlphaRow[] | null>(null);
  const [offset, setOffset] = useState(0);
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const marks = [sharpe, fitness, turnover];
  const valid = marks.every((mark) => mark.trim() && Number.isFinite(Number(mark)) && Number(mark) >= 0)
    && Number(turnover) <= 100;
  const usableDates = from && (!before || before > from);
  const currentScope = [scope.region, scope.delay == null ? null : `D${scope.delay}`, scope.universe].filter(Boolean).join(' · ');
  const run = async (action: 'fetch' | 'screen' | 'pnl' | 'browse', pageOffset = 0) => {
    setBusy(action);
    setError('');
    setMessage('');
    try {
      if (action === 'fetch') {
        await api.syncQueue({
          job: 'alphas', set: 'unsubmitted', full: false, scope, skipPnl: true,
          filter: { kind: 'REGULAR', createdFrom: utcDay(from), createdBefore: utcDay(before) },
        });
        setMessage('Fetch queued. Use Queue to check progress, pause, or resume from the last saved date window.');
      } else if (action === 'browse') {
        setSaved(await api.alphas({ ...scope, status: 'UNSUBMITTED', kind: 'REGULAR', createdFrom: from, createdBefore: before || null, order: 'newest', limit: 51, offset: pageOffset }));
        setOffset(pageOffset);
        setResult(null);
      } else if (action === 'pnl') {
        const alphaIds = result?.missingPnl.slice(0, 100) ?? [];
        if (!alphaIds.length) return;
        await api.syncQueue({ job: 'pnl', limit: alphaIds.length, alphaIds, scope, refresh: false });
        setMessage(`Queued daily PnL for ${alphaIds.length} candidates. Screen again after the Queue job finishes.`);
      } else {
        setSaved(null);
        setResult(await api.screenUnsubmitted({ ...scope, createdFrom: from, createdBefore: before || null, minSharpe: Number(sharpe),
          minFitness: Number(fitness), maxTurnover: Number(turnover) / 100 }, historyYears, needsRepair));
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
        <div className="grid grid-cols-2 gap-2">
          <Field label="Check coverage"><NativeSelect value={needsRepair ? 'repair' : 'pass'} onChange={(e) => {
            setNeedsRepair(e.target.value === 'repair'); setResult(null);
          }}><option value="pass">All checks pass</option><option value="repair">Repairable · 75% pass</option></NativeSelect></Field>
          <Field label="Minimum daily PnL"><NativeSelect value={historyYears} onChange={(e) => {
            setHistoryYears(Number(e.target.value)); setResult(null);
          }}>{[6, 7, 8].map((year) => <option key={year} value={year}>{year} years</option>)}</NativeSelect></Field>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" loading={busy === 'fetch'} disabled={!!busy || !usableDates} onClick={() => void run('fetch')}>Queue BRAIN fetch</Button>
          <Button size="sm" variant="outline" loading={busy === 'browse'} disabled={!!busy || !usableDates} onClick={() => void run('browse')}>Browse saved for these dates</Button>
          <Button size="sm" variant="accent" loading={busy === 'screen'} disabled={!!busy || !valid} onClick={() => void run('screen')}>Screen saved alphas</Button>
        </div>
        {message ? <p role="status" className="text-xs text-hi">{message}</p> : null}
        {error ? <p role="alert" className="text-xs text-danger-ink">{error}</p> : null}
      </Card>
      {saved ? <Card flat className="grid gap-2 p-2">
        <p className="text-xs text-md">Saved unsubmitted runs in this scope and date range. Daily P&amp;L and check history are optional here.</p>
        {!saved.length ? <p className="text-xs">No saved runs in this date range. If a fetch is queued, open Queue to check its progress.</p> : null}
        {saved.slice(0, 50).map((alpha) => <div key={alpha.alphaId} className="flex items-center justify-between gap-2 border-t border-border pt-1.5 text-xs">
          <span className="min-w-0 truncate">{alpha.name || alpha.alphaId} · {alpha.dateCreated?.slice(0, 10)} · {alpha.region} D{alpha.delay}</span>
          <Button size="sm" variant="ghost" onClick={() => openAlpha(alpha.alphaId)}>Open</Button>
        </div>)}
        <div className="flex gap-2">
          <Button size="sm" variant="outline" disabled={offset === 0 || !!busy} onClick={() => void run('browse', offset - 50)}>Previous</Button>
          <Button size="sm" variant="outline" disabled={saved.length < 51 || !!busy} onClick={() => void run('browse', offset + 50)}>Next</Button>
        </div>
      </Card> : null}
      <p className="text-xs text-lo">Reviews up to 600 high-Sharpe regular alphas. The screen excludes short, flat or jump-dominated daily PnL and ranks candidates against datasets in up to 1,500 recent active alphas.</p>
      {result ? <Card flat className="flex flex-wrap items-center justify-between gap-2 p-2 text-xs">
        <span>{result.rejectedHistory} failed the history or trust checks · {result.missingPnl.length} need daily PnL</span>
        {result.missingPnl.length ? <Button size="sm" variant="outline" loading={busy === 'pnl'} disabled={!!busy} onClick={() => void run('pnl')}>Queue PnL for {Math.min(100, result.missingPnl.length)}</Button> : null}
      </Card> : null}
      {result?.rows.length === 0 ? <p className="text-xs text-md">No saved alphas met the metrics, check, history and dataset requirements.</p> : null}
      {result?.rows.map(({ alpha, datasets, newDatasets, recentDatasetUses, historyYears, passingChecks, totalChecks }) => <Card key={alpha.alphaId} flat className="grid min-w-0 gap-1 p-2">
        <div className="flex flex-wrap items-center justify-between gap-1 text-xs">
          <span className="font-semibold">{alpha.name || alpha.alphaId} · {alpha.region} D{alpha.delay}</span>
          <Button size="sm" variant="outline" onClick={() => openAlpha(alpha.alphaId)}>Open alpha</Button>
          {passingChecks < totalChecks ? <Button size="sm" variant="ghost" onClick={() => { close(); openWorkspace('repair', alpha.alphaId); }}>Repair</Button> : null}
        </div>
        <p className="truncate font-data text-xs text-lo" title={alpha.code ?? undefined}>{alpha.code}</p>
        <p className="text-xs text-md">Sharpe {alpha.is?.sharpe?.toFixed(2)} · Fitness {alpha.is?.fitness?.toFixed(2)} · Turnover {((alpha.is?.turnover ?? 0) * 100).toFixed(1)}%</p>
        <p className="text-xs text-md">{passingChecks}/{totalChecks} checks passed · {historyYears.toFixed(1)} PnL years</p>
        <p className="break-words text-xs text-md">{datasets.join(', ')} · {newDatasets} new · {recentDatasetUses} recent uses</p>
      </Card>)}
    </div>
  </Drawer>;
}
