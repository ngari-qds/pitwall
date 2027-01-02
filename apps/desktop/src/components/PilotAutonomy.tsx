import { useEffect, useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect } from '@pitwall/ui';
import { errorMessage } from '../ipc';
import { openMissions } from '../lib/intent';

type Scope = { instrumentType: string; region: string; delay: number; universe: string };
type Round = { missionId: string; method: string; reserved: number; used: number; tested: number; trusted: number; shortlist: number; bestSharpe?: number; medianTurnover?: number };
type Run = { id: string; goal: string; scope: Scope; limit: number; rounds: number; phase: string; paused: boolean; missionId?: string; sources?: { title: string; url: string; excerpt: string }[]; events: string[]; completed: Round[] };
type Check = { role: string; method?: string; provider?: string; model?: string };
const label = (scope: Scope) => `${scope.region} D${scope.delay} · ${scope.universe} · ${scope.instrumentType}`;
const name = (value: string) => value.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase();

export function PilotAutonomy({ active, scopes }: { active: boolean; scopes: Scope[] }) {
  const [run, setRun] = useState<Run | null>();
  const [goal, setGoal] = useState('');
  const [scopeKey, setScopeKey] = useState('');
  const [sourceUrl, setSourceUrl] = useState('');
  const [budget, setBudget] = useState('9');
  const [rounds, setRounds] = useState('3');
  const [ai, setAi] = useState(false);
  const [comparison, setComparison] = useState(false);
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [checks, setChecks] = useState<Check[]>([]);
  const [error, setError] = useState('');
  const [confirmation, setConfirmation] = useState(false);

  useEffect(() => {
    if (!active) return;
    let current = true;
    const poll = () => void invoke<Run | null>('pilot_loop', { charter: null, command: null }).then(
      (next) => { if (current) setRun(next); },
      (reason) => { if (current) setError(errorMessage(reason)); },
    );
    poll();
    const timer = window.setInterval(poll, 4_000);
    return () => { current = false; window.clearInterval(timer); };
  }, [active]);

  const scope = scopes.find((item) => label(item) === scopeKey);
  const running = run && !['complete', 'stopped', 'failed'].includes(run.phase);
  const reserved = run?.completed.reduce((sum, round) => sum + round.reserved, 0) ?? 0;

  async function update(charter: unknown, command: string | null) {
    setBusy(true); setError('');
    try {
      setRun(await invoke<Run | null>('pilot_loop', { charter, command }));
      setConfirmation(false);
    } catch (reason) { setError(errorMessage(reason)); }
    finally { setBusy(false); }
  }

  function approve(event: FormEvent) {
    event.preventDefault();
    if (!scope) return;
    if (!confirmation) { setConfirmation(true); return; }
    void update({ goal, scope, limit: Number(budget), rounds: Number(rounds), useModel: ai, comparison, sourceUrl: sourceUrl.trim() || null }, null);
  }

  async function testModels() {
    setTesting(true); setError(''); setChecks([]);
    try { setChecks(await invoke<Check[]>('pilot_model_check')); }
    catch (reason) { setError(errorMessage(reason)); }
    finally { setTesting(false); }
  }

  return <details className="rounded border border-border p-2.5" open={running ? true : undefined}>
    <summary className="cursor-pointer text-sm font-semibold">Autonomous research</summary>
    <div className="mt-2 grid gap-2">
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {run ? <Card flat className="grid gap-1.5 p-2.5">
        <div className="flex flex-wrap justify-between gap-1.5"><strong className="text-sm">{label(run.scope)}</strong><Badge>{run.paused ? 'paused' : name(run.phase)}</Badge></div>
        <p className="break-words text-xs text-md">{run.goal}</p>
        <p className="text-xs text-md">{run.completed.length}/{run.rounds} rounds reviewed · {reserved}/{run.limit} simulations reserved in reviewed rounds</p>
        {run.sources?.length ? <details className="text-xs"><summary className="cursor-pointer">Saved public evidence ({run.sources.length})</summary>
          {run.sources.map((source) => <div className="my-2 break-words text-md" key={source.url}><strong>{source.title || source.url}</strong><p>{source.url}</p><p>{source.excerpt}</p></div>)}
        </details> : null}
        {run.events.length ? <ul className="grid gap-1 border-t border-border pt-2 text-xs text-md">{run.events.slice(-5).reverse().map((event, i) => <li key={i}>{event}</li>)}</ul> : null}
        {run.completed.map((round, i) => <div key={round.missionId} className="grid gap-1 border-t border-border pt-2 text-xs">
          <strong>Round {i + 1} · {name(round.method)}</strong>
          <span className="text-md">{round.used}/{round.reserved} simulations · {round.trusted}/{round.tested} trusted · {round.shortlist} shortlisted</span>
          {round.bestSharpe != null ? <span className="font-data">Best trusted Sharpe {round.bestSharpe.toFixed(2)}</span> : null}
          <Button size="sm" variant="ghost" className="justify-self-start" onClick={() => openMissions('missions', round.missionId)}>Open round results</Button>
        </div>)}
        <div className="flex flex-wrap gap-1.5">
          {running ? <>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void update(null, run.paused ? 'resume' : 'pause')}>{run.paused ? 'Resume' : 'Pause'}</Button>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void update(null, 'stop')}>Stop</Button>
          </> : null}
          {run.missionId ? <Button size="sm" variant="ghost" onClick={() => openMissions('missions', run.missionId)}>Open latest experiment</Button> : null}
        </div>
      </Card> : null}
      {run !== undefined && !running ? <form className="grid gap-2" onSubmit={approve}>
        <Field label="Research goal (optional)"><Input maxLength={180} value={goal} onChange={(e) => { setGoal(e.target.value); setConfirmation(false); }} /></Field>
        <Field label="Mounted scope"><NativeSelect value={scopeKey} onChange={(e) => { setScopeKey(e.target.value); setConfirmation(false); }}>
          <option value="">Choose a scope</option>{scopes.map((item) => <option key={label(item)} value={label(item)}>{label(item)}</option>)}
        </NativeSelect></Field>
        <div className="grid grid-cols-2 gap-2">
          <Field label="Total simulations"><Input inputMode="numeric" value={budget} onChange={(e) => { setBudget(e.target.value); setConfirmation(false); }} /></Field>
          <Field label="Maximum rounds"><NativeSelect value={rounds} onChange={(e) => { setRounds(e.target.value); setConfirmation(false); }}><option value="1">1</option><option value="2">2</option><option value="3">3</option></NativeSelect></Field>
        </div>
        <Field label="Public source URL for the Pilot browser (optional)"><Input value={sourceUrl} maxLength={2000} autoComplete="off" onChange={(e) => { setSourceUrl(e.target.value); setConfirmation(false); }} /></Field>
        <Checkbox label="Compare a follow-up even if round one finds a shortlist" checked={comparison} onChange={(e) => { setComparison(e.target.checked); setConfirmation(false); }} />
        <Checkbox label="Use AI specialists. Share goal, scope, source excerpts and aggregate results with configured providers." checked={ai} onChange={(e) => { setAi(e.target.checked); setConfirmation(false); }} />
        {confirmation ? <Callout tone="gold">Approve up to {budget} simulations in {scope ? label(scope) : 'the selected scope'}. The Pilot can start follow-up rounds within this limit.{sourceUrl.trim() ? " It may read the approved page and one relevant page on the same site." : ""}</Callout> : null}
        <Button size="sm" variant="accent" type="submit" loading={busy} disabled={!scope || !/^\d+$/.test(budget) || Number(budget) < Number(rounds) || Number(budget) > 25}>{confirmation ? 'Approve and run' : 'Review charter'}</Button>
      </form> : null}
      <Button size="sm" variant="outline" loading={testing} onClick={() => void testModels()}>Test specialist models</Button>
      {checks.map((check) => <p className="text-xs text-md" key={check.role}>{check.role} · {check.model ? `${check.provider} / ${check.model} returned ${name(check.method ?? '')}` : 'No valid live answer'}</p>)}
    </div>
  </details>;
}
