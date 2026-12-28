import { useState } from 'react';
import { Button, Callout, Checkbox } from '@pitwall/ui';
import { api, errorMessage, type AqpPlan } from '../../ipc';

export function AqpMonthly({ eventId }: { eventId: string }) {
  const [plan, setPlan] = useState<AqpPlan | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run(apply: boolean) {
    setBusy(true);
    setError(null);
    const ids = apply && confirm ? (plan?.candidates.map((alpha) => alpha.alphaId) ?? []) : [];
    setConfirm(false);
    try {
      for (const id of ids) await api.aqpAllocate(eventId, id, true);
      setPlan(await api.aqpPlan(eventId));
    } catch (e) {
      setError(errorMessage(e));
      if (apply) setPlan(await api.aqpPlan(eventId).catch(() => null));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mt-3 grid gap-2">
      <Button size="sm" variant="outline" loading={busy} onClick={() => void run(false)}>Analyse monthly AQP allocation</Button>
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {plan ? <div className="grid gap-2 text-sm text-hi">
        <p className="text-md">{plan.allocated} of 3 monthly places filled.</p>
        <p className="text-xs text-md">{plan.bookSize} active USA alphas previously allocated · {plan.bookMissingHistory} without enough dated book history · {plan.missingCandidateHistory} candidates without enough daily PnL.</p>
        {plan.unlabeledOs ? <p className="text-xs text-md">{plan.unlabeledOs} candidates reported OS metrics without an OS start date. Their PnL is treated as provisional.</p> : null}
        {!plan.candidates.length && plan.allocated < 3 ? <Callout tone="gold">No addition improved both evaluation periods with sufficient overlapping history. Fetch missing daily PnL and analyse again.</Callout> : null}
        {plan.candidates.map((alpha) => (
          <div key={alpha.alphaId} className="flex flex-wrap items-center justify-between gap-2 border-t border-border py-2">
            <span>{alpha.name ?? alpha.alphaId} <span className="font-mono text-xs">{alpha.name ? alpha.alphaId : ''}</span></span>
            <span className="text-md">{alpha.sample === 'IS' ? 'Provisional IS' : 'OS'} Sharpe {alpha.sharpe.toFixed(2)} · {alpha.alignedDays} matched days · book correlation {alpha.maxOverlap?.toFixed(2) ?? 'unmeasured'}</span>
            <p className="basis-full text-xs text-md">Risk-adjusted improvement {alpha.earlierGain.toFixed(2)} earlier · {alpha.holdoutGain.toFixed(2)} on the final 63 days · turnover {alpha.turnover == null ? 'unknown' : `${(100 * alpha.turnover).toFixed(1)}%`} · {alpha.datasets.join(', ') || 'Dataset unknown'}</p>
          </div>
        ))}
        {plan.candidates.length > 0 ? <>
          <Checkbox checked={confirm} onChange={(e) => setConfirm(e.target.checked)}
            label={`Apply ${eventId} to these ${plan.candidates.length} active Alphas`} />
          <Button size="sm" variant="accent" disabled={!confirm || busy} onClick={() => void run(true)}>Allocate reviewed Alphas</Button>
        </> : null}
      </div> : null}
    </div>
  );
}
