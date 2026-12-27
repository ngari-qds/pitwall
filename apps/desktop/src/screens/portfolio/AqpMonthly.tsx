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
        {plan.candidates.map((alpha) => (
          <div key={alpha.alphaId} className="flex flex-wrap items-center justify-between gap-2 border-t border-border py-2">
            <span>{alpha.name ?? alpha.alphaId} <span className="font-mono text-xs">{alpha.name ? alpha.alphaId : ''}</span></span>
            <span className="text-md">{alpha.sample} Sharpe {alpha.sharpe.toFixed(2)} · overlap {alpha.maxOverlap?.toFixed(2) ?? 'unmeasured'}</span>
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
