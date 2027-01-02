import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Card, Field, Input, NativeSelect } from '@pitwall/ui';
import { errorMessage, type SimSettings } from '../ipc';
import { openQueue } from '../lib/intent';
import { openBench, openChinaLab, sendToWorkbench } from '../lib/workbenchDraft';

type Scope = { instrumentType: string; region: string; delay: number; universe: string };
type Arm = { expression: string; canonicalHash: string; operator: string };
type LadderPreview = { settings: SimSettings; rung: number; candidates: Arm[] };
type Trial = { rank?: number; state: string; sharpe?: number; fitness?: number; turnover?: number; alphaId?: string };
type LadderReceipt = { batch: string; queued: { error?: string; reused?: unknown }[] };
type Coverage = { activeSubmissions: number; usableSamples: number; legacyActive: number; segments: Record<string, number> };
type Spc = { prompt: { id: string; name: string; promptText: string; region?: string; sector?: string; modelVersion?: string; status: string; problems: string[] }; check?: { positions: unknown[]; problems: string[] }; segments: string[] };
type China = { advice?: { reason: string; method?: string; openBaseline?: string }; report: { baseline: string; catalogChecked: boolean; inverse?: string; inverseStats?: { sharpe?: number }; baselineStats?: { sharpe?: number }; variants: { method: string; family: string }[]; notes: string[] }; trials: Trial[] };

const scopeLabel = (scope: Scope) => `${scope.region} D${scope.delay} · ${scope.universe} · ${scope.instrumentType}`;
const number = (value?: number) => value == null ? '—' : value.toFixed(2);
const invokeWorkflow = <T,>(operation: string, options: Record<string, unknown> = {}) =>
  invoke<T>('pilot_workflow', { request: { operation, ...options } });

export function PilotWorkflows({ scopes, allowed, selectedAlpha }: { scopes: Scope[]; allowed: string[]; selectedAlpha?: string }) {
  const [scopeKey, setScopeKey] = useState('');
  const [fields, setFields] = useState('');
  const [parent, setParent] = useState('');
  const [batch, setBatch] = useState('');
  const [ladder, setLadder] = useState<LadderPreview>();
  const [ladderResults, setLadderResults] = useState<Trial[]>();
  const [goal, setGoal] = useState('');
  const [draftId, setDraftId] = useState('');
  const [draft, setDraft] = useState<Spc>();
  const [coverage, setCoverage] = useState<Coverage>();
  const [alpha, setAlpha] = useState('');
  const [china, setChina] = useState<China>();
  const [busy, setBusy] = useState('');
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const scope = scopes.find((item) => scopeLabel(item) === scopeKey);
  const chinaId = (alpha || selectedAlpha || '').trim();
  const available = (id: string) => allowed.includes(id);
  const ladderInput = () => ({ scope, fields: fields.split(/[\s,]+/).filter(Boolean), parent: parent.trim() || null });
  useEffect(() => { setLadder(undefined); }, [fields, parent, scopeKey]);
  useEffect(() => { setChina(undefined); }, [chinaId]);
  async function run(name: string, work: () => Promise<void>) {
    if (busy) return;
    setBusy(name); setError(''); setMessage('');
    try { await work(); } catch (reason) { setError(errorMessage(reason)); }
    finally { setBusy(''); }
  }
  return <details className="rounded border border-border p-2.5">
    <summary className="cursor-pointer text-sm font-semibold">Research workflows</summary>
    <div className="mt-2 grid gap-2">
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {message ? <Callout tone="accent">{message}</Callout> : null}
      {available('ladder') ? <details className="rounded border border-border p-2">
        <summary className="cursor-pointer text-sm font-semibold">Ladder</summary>
        <div className="mt-2 grid gap-2">
          <Field label="Ladder scope"><NativeSelect value={scopeKey} onChange={(e) => setScopeKey(e.target.value)}><option value="">Choose a scope</option>{scopes.map((value) => <option key={scopeLabel(value)} value={scopeLabel(value)}>{scopeLabel(value)}</option>)}</NativeSelect></Field>
          <Field label="Field IDs (optional, comma-separated)"><Input value={fields} onChange={(e) => setFields(e.target.value)} autoComplete="off" /></Field>
          <Field label="Wrap the best trusted result from batch"><Input value={parent} onChange={(e) => setParent(e.target.value)} placeholder="Optional Pilot Ladder batch ID" autoComplete="off" /></Field>
          <Button size="sm" variant="outline" disabled={!scope || !!busy} onClick={() => void run('ladder', async () => { setLadder(await invokeWorkflow('ladder-preview', ladderInput())); })}>Preview rung</Button>
          {ladder ? <Card flat className="grid gap-2 p-2">
            <strong className="text-xs">Rung {ladder.rung} · {ladder.candidates.length} checked expressions</strong>
            {ladder.candidates.map((arm) => <div key={arm.canonicalHash} className="flex min-w-0 items-center gap-2 text-xs">
              <code className="min-w-0 flex-1 truncate" title={arm.expression}>{arm.expression}</code>
              <Button size="sm" variant="ghost" onClick={() => { sendToWorkbench({ expression: arm.expression, settings: ladder.settings }); openBench('alpha'); }}>Open</Button>
            </div>)}
            <Button size="sm" variant="accent" disabled={!ladder.candidates.length || !!busy} onClick={() => void run('ladder queue', async () => {
              const receipt = await invokeWorkflow<LadderReceipt>('ladder-queue', { ...ladderInput(), reviewed: ladder.candidates.map((arm) => arm.canonicalHash) });
              setBatch(receipt.batch);
              const reused = receipt.queued.filter((item) => item.reused).length;
              const errors = receipt.queued.filter((item) => item.error).length;
              setMessage(`Queued ${receipt.queued.length - reused - errors} · ${reused} reused · ${errors} failed. Batch ${receipt.batch}.`);
              setLadder(undefined);
            })}>Queue {ladder.candidates.length} reviewed simulations</Button>
          </Card> : null}
          <Field label="View a Pilot Ladder batch"><Input value={batch} onChange={(e) => setBatch(e.target.value)} autoComplete="off" /></Field>
          <div className="flex flex-wrap gap-1.5">
            <Button size="sm" variant="outline" disabled={!batch.trim() || !!busy} onClick={() => void run('ladder results', async () => { const result = await invokeWorkflow<{ results: Trial[] }>('ladder-results', { batch: batch.trim() }); setLadderResults(result.results); })}>Rank results</Button>
            <Button size="sm" variant="ghost" onClick={() => openQueue('now')}>Open Queue</Button>
          </div>
          {ladderResults?.length ? <div className="grid gap-1 text-xs">
            {ladderResults.slice().sort((a, b) => (a.rank ?? Infinity) - (b.rank ?? Infinity)).slice(0, 8).map((trial, i) => <p key={i}>{trial.rank ? `#${trial.rank}` : trial.state} · Sharpe {number(trial.sharpe)} · Fitness {number(trial.fitness)} · {trial.alphaId ?? 'No alpha ID'}</p>)}
            <Button size="sm" variant="outline" disabled={!ladderResults.some((trial) => trial.rank != null)} onClick={() => setParent(batch.trim())}>Use ranked winner as parent</Button>
          </div> : null}
        </div>
      </details> : null}
      {available('spc') ? <details className="rounded border border-border p-2">
        <summary className="cursor-pointer text-sm font-semibold">SPC research</summary>
        <div className="mt-2 grid gap-2">
          <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void run('spc coverage', async () => { setCoverage(await invokeWorkflow('spc-coverage')); })}>Audit active BRAIN coverage</Button>
          {coverage ? <Card flat className="grid gap-1 p-2 text-xs"><strong>{Object.keys(coverage.segments).length} covered segments</strong><p>{coverage.usableSamples} current-schema samples · {coverage.legacyActive} legacy active</p><p className="text-md">{Object.entries(coverage.segments).map(([segment, count]) => `${segment} ${count}`).join(' · ')}</p></Card> : null}
          <Field label="Hypothesis (optional)"><Input maxLength={400} value={goal} onChange={(e) => setGoal(e.target.value)} /></Field>
          <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void run('spc draft', async () => {
            const result = await invokeWorkflow<{ coverage: Coverage; draft: Spc }>('spc-draft', { goal, region: null, sector: null });
            setCoverage(result.coverage); setDraft(result.draft); setDraftId(result.draft.prompt.id);
          })}>Draft for underrepresented segments</Button>
          <Field label="Saved SPC draft ID"><Input value={draftId} onChange={(e) => setDraftId(e.target.value)} autoComplete="off" /></Field>
          <div className="flex flex-wrap gap-1.5">
            <Button size="sm" variant="outline" disabled={!draftId.trim() || !!busy} onClick={() => void run('spc run', async () => { setDraft(await invokeWorkflow('spc-run', { id: draftId.trim(), model: null })); })}>Run a grounded sample</Button>
            <Button size="sm" variant="outline" disabled={!draftId.trim() || !!busy} onClick={() => void run('spc verification', async () => { setDraft(await invokeWorkflow('spc-verify', { id: draftId.trim() })); })}>Verify listings</Button>
            <Button size="sm" variant="ghost" onClick={() => openBench(available('spc-research') ? 'spc-research' : 'spc')}>Open Workbench</Button>
          </div>
          {draft ? <Card flat className="grid gap-1 p-2 text-xs">
            <strong>{draft.prompt.name}</strong><p className="text-md">{[draft.prompt.region, draft.prompt.sector, draft.prompt.modelVersion, draft.prompt.status].filter(Boolean).join(' · ')}</p>
            {draft.check ? <p>{draft.check.positions.length} positions · {draft.check.problems.length} output issues</p> : null}
            {draft.prompt.problems?.length ? <ul>{draft.prompt.problems.slice(0, 6).map((problem, i) => <li key={i}>{problem}</li>)}</ul> : null}
            <details><summary className="cursor-pointer">View draft prompt</summary><p className="max-h-52 overflow-y-auto whitespace-pre-wrap text-md">{draft.prompt.promptText}</p></details>
          </Card> : null}
        </div>
      </details> : null}
      {available('china-lab') ? <details className="rounded border border-border p-2">
        <summary className="cursor-pointer text-sm font-semibold">China Lab</summary>
        <div className="mt-2 grid gap-2">
          <Field label="Cached CHN baseline ID"><Input value={alpha} placeholder={selectedAlpha ?? 'CHN alpha ID'} onChange={(e) => setAlpha(e.target.value)} autoComplete="off" /></Field>
          <Button size="sm" variant="outline" disabled={!chinaId || !!busy} onClick={() => void run('china inspection', async () => { setChina(await invokeWorkflow('china-preview', { baseline: chinaId })); })}>Inspect matched-sign experiment</Button>
          {china ? <Card flat className="grid gap-1.5 p-2 text-xs">
            <strong>{china.report.baseline} · <Badge>{china.report.catalogChecked ? 'Catalog checked' : 'Catalog needed'}</Badge></strong>
            <p>Original Sharpe {number(china.report.baselineStats?.sharpe)} · Inverse Sharpe {number(china.report.inverseStats?.sharpe)}</p>
            <p className="text-md">{china.trials.length} tracked trials · {china.report.variants.length} available controls</p>
            {china.report.notes.slice(0, 3).map((note) => <p key={note} className="text-md">{note}</p>)}
            {china.advice ? <div className="grid gap-1.5 border-t border-border pt-2">
              <p>{china.advice.reason}</p>
              {china.advice.method ? <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void run('china control', async () => {
                const result = await invokeWorkflow<{ error?: string; reused?: unknown }[]>('china-queue-follow-up', { baseline: chinaId, method: china.advice?.method });
                setMessage(result[0]?.error ?? (result[0]?.reused ? 'Reused the existing CHN control.' : 'Queued one checked CHN control.'));
              })}>Queue {china.advice.method} (1)</Button> : null}
              {china.advice.openBaseline ? <Button size="sm" variant="outline" onClick={() => setAlpha(china.advice?.openBaseline ?? '')}>Use measured inverse as baseline</Button> : null}
            </div> : null}
            <div className="flex flex-wrap gap-1.5">
              <Button size="sm" variant="accent" disabled={!china.report.catalogChecked || !!busy} onClick={() => void run('china pair', async () => {
                const rows = await invokeWorkflow<{ error?: string; reused?: unknown }[]>('china-pair', { baseline: chinaId });
                setMessage(`${rows.filter((row) => !row.error && !row.reused).length} queued · ${rows.filter((row) => row.reused).length} reused · ${rows.filter((row) => row.error).length} failed.`);
              })}>Queue matched pair (up to 2)</Button>
              <Button size="sm" variant="outline" disabled={!!busy} onClick={() => void run('china review', async () => { setChina(await invokeWorkflow('china-follow-up', { baseline: chinaId })); })}>Refresh results</Button>
              <Button size="sm" variant="ghost" onClick={() => openChinaLab(chinaId)}>Open China Lab</Button>
            </div>
          </Card> : null}
        </div>
      </details> : null}
    </div>
  </details>;
}
