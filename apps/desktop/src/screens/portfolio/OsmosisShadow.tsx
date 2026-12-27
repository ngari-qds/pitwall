import { useEffect, useState } from 'react';
import { Badge, Button, Card } from '@pitwall/ui';
import { api, errorMessage, type CatalogScope, type ShadowAllocation } from '../../ipc';

export function OsmosisShadow({ scope, points }: { scope: CatalogScope; points?: [string, number][] }) {
  const [view, setView] = useState<ShadowAllocation | null>(null);
  const [busy, setBusy] = useState(false);
  const [replace, setReplace] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    api.osmosisShadow(scope).then((value) => { if (active) setView(value); })
      .catch((e) => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, [scope]);
  async function refresh(candidate?: [string, number][]) {
    setBusy(true);
    setError('');
    try {
      setView(await api.osmosisShadow(scope, candidate));
      setReplace(false);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return <Card className="grid gap-2 p-3 text-xs">
    <header className="flex flex-wrap items-center justify-between gap-2">
      <h3 className="text-sm font-semibold">Shadow allocation</h3>
      <div className="flex flex-wrap gap-1">
        {view ? <Button size="sm" variant="outline" disabled={busy} onClick={() => void refresh()}>Refresh evidence</Button> : null}
        {points ? <Button size="sm" variant="outline" disabled={busy} onClick={() => view && !replace ? setReplace(true) : void refresh(points)}>
          {replace ? 'Confirm replacement' : view ? 'Replace shadow' : 'Track proposal'}
        </Button> : null}
        {replace ? <Button size="sm" variant="ghost" onClick={() => setReplace(false)}>Keep current shadow</Button> : null}
      </div>
    </header>
    {error ? <p role="alert" className="text-danger-ink">{error}</p> : null}
    {view ? <>
      <p><Badge variant={view.eligibleForReview ? 'success' : 'neutral'}>{view.eligibleForReview ? 'Ready for review' : 'Collecting evidence'}</Badge>{' '}
        {new Date(view.book.startedAt).toLocaleDateString()} · {view.sharedDays} shared days · {view.missingPnl} alpha series missing</p>
      <table className="w-full text-left">
        <thead><tr><th>Frozen point book</th><th>Alphas</th><th>Sharpe</th><th>Drawdown</th></tr></thead>
        <tbody>
          <tr><td>Baseline</td><td>{view.book.baseline.length}</td><td>{view.baselineSharpe?.toFixed(2) ?? '—'}</td><td>{view.sharedDays ? view.baselineDrawdown.toPrecision(3) : '—'}</td></tr>
          <tr><td>Challenger</td><td>{view.book.challenger.length}</td><td>{view.challengerSharpe?.toFixed(2) ?? '—'}</td><td>{view.sharedDays ? view.challengerDrawdown.toPrecision(3) : '—'}</td></tr>
        </tbody>
      </table>
    </> : null}
    <p className="text-lo">Tracks both portfolios locally from the next UTC date. Review requires 30 shared days, a Sharpe gain of at least 0.05 and no larger drawdown. Tracking leaves BRAIN points untouched.</p>
  </Card>;
}
