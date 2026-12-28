import { useEffect, useState } from 'react';
import { Badge, Button, Card, Callout } from '@pitwall/ui';
import { Drawer } from '../../components/Drawer';
import { api, errorMessage, type RepairPlan, type SimSettings } from '../../ipc';

export function RepairChecks({ alphaId, close, onWorkbench, onFields }: {
  alphaId: string;
  close: () => void;
  onWorkbench?: (expression: string, settings: SimSettings) => void;
  onFields?: () => void;
}) {
  const [plan, setPlan] = useState<RepairPlan | null>(null);
  const [error, setError] = useState('');
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    let current = true;
    setPlan(null);
    setError('');
    api.repairPlan(alphaId).then((next) => { if (current) setPlan(next); },
      (cause) => { if (current) setError(errorMessage(cause)); });
    return () => { current = false; };
  }, [alphaId]);
  return <Drawer open title="Repair submission checks" subtitle={alphaId} onClose={close}>
    <div className="grid gap-2">
      {error ? <Callout tone="danger" title="Could not load checks">{error}</Callout> : null}
      {!plan && !error ? <p role="status" className="text-sm text-md">Reading saved checks…</p> : null}
      {plan ? <>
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
          : <p className="text-xs text-md">There are no saved failed checks. Refresh the submission checks to review new results.</p>}
        {plan.failures.map(({ check, diagnosis, variants, fieldResearch }) =>
          <Card key={check.name} flat className="grid min-w-0 gap-2 p-3">
            <div className="flex flex-wrap items-center justify-between gap-1">
              <h3 className="text-sm font-semibold">{check.name.replaceAll('_', ' ')}</h3><Badge variant="danger">Fail</Badge>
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
            </div>)}
            {fieldResearch && onFields ? <Button size="sm" variant="ghost" className="justify-self-start" onClick={onFields}>Explore field and structure changes</Button> : null}
          </Card>)}
      </> : null}
    </div>
  </Drawer>;
}
