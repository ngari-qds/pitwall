import { useEffect, useState } from 'react';
import { Button, Card, Field, Input, NativeSelect } from '@pitwall/ui';
import { api, errorMessage, type MissionDetail, type ScopeStatus } from '../../ipc';

export function QuotaPlanner({ onPlanned, expanded = false }: { onPlanned: (plan: MissionDetail) => void; expanded?: boolean }) {
  const [open, setOpen] = useState(expanded);
  const [scopes, setScopes] = useState<ScopeStatus[] | null>(null);
  const [scope, setScope] = useState('');
  const [goal, setGoal] = useState('');
  const [budget, setBudget] = useState('20');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!open) return;
    let active = true;
    api.dataOverview().then((data) => {
      if (active) setScopes(data.scopes.filter((s) => s.fields > 0));
    }).catch((e) => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, [open]);
  const selected = scopes?.find((s) => s.label === scope);
  async function propose() {
    if (!selected || !goal.trim()) return;
    setBusy(true);
    setError(null);
    try { onPlanned(await api.quotaExperiment(goal.trim(), selected.scope, Number(budget))); }
    catch (e) { setError(errorMessage(e)); }
    finally { setBusy(false); }
  }

  return <Card className="grid shrink-0 gap-2 p-3">
    <Button size="sm" variant="outline" aria-expanded={open} onClick={() => setOpen(!open)}>Quota-aware experiment</Button>
    {open ? <form className="grid gap-2" onSubmit={(e) => { e.preventDefault(); void propose(); }}>
      <Field label="Research goal"><Input value={goal} onChange={(e) => setGoal(e.target.value)} placeholder="Low-turnover fundamental signals" required /></Field>
      <Field label="Synced scope"><NativeSelect value={scope} onChange={(e) => setScope(e.target.value)} required>
        <option value="">{scopes == null ? 'Loading scopes…' : 'Choose a scope'}</option>
        {scopes?.map((s) => <option key={s.label} value={s.label}>{s.label}</option>)}
      </NativeSelect></Field>
      <Field label="Maximum simulations"><Input type="number" value={budget} min={1} max={1000} step={1} required onChange={(e) => setBudget(e.target.value)} /></Field>
      <p className="text-xs text-lo">Rules only. Pitwall proposes small waves within available quota and saves a draft for review.</p>
      {scopes?.length === 0 ? <p className="text-xs text-lo">Sync a scope’s fields in Data first.</p> : null}
      {error ? <p role="alert" className="text-xs text-danger-ink">{error}</p> : null}
      <Button type="submit" size="sm" variant="accent" loading={busy} disabled={!selected || busy || !goal.trim()}>Draft experiment</Button>
    </form> : null}
  </Card>;
}
