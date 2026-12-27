import { useEffect, useState } from 'react';
import { Badge, Button, Card, NativeSelect } from '@pitwall/ui';
import { api, errorMessage, type AlphaFamilyScore, type ExperimentSummary, type ExperimentView } from '../ipc';
import { Drawer } from './Drawer';

const time = (at: number) => new Date(at).toLocaleString();
function exportExperiment(view: ExperimentView) {
  const file = new Blob([JSON.stringify({ version: 1, exportedAt: new Date().toISOString(), ...view }, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(file);
  const link = document.createElement('a');
  link.href = url;
  link.download = 'pitwall-experiment.json';
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

const sharpe = (v: number | null) => v == null ? '—' : v.toFixed(2);

export function ExperimentDrawer({ reference, onClose }: { reference: string | null; onClose: () => void }) {
  const [draft, setDraft] = useState('');
  const [saving, setSaving] = useState(false);
  const [feedbackError, setFeedbackError] = useState('');
  const [view, setView] = useState<ExperimentView | null | undefined>();
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!reference) return;
    let active = true;
    setView(undefined);
    setError(null);
    api.experiment(reference).then((result) => { if (active) { setView(result); setDraft(result?.feedback ?? ''); setFeedbackError(''); } })
      .catch((e) => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, [reference]);
  async function saveFeedback(current: ExperimentView) {
    setSaving(true);
    setFeedbackError('');
    try {
      const feedback = draft.trim();
      await api.experimentFeedback(current.summary.id, feedback);
      setDraft(feedback);
      setView((next) => next?.summary.id === current.summary.id ? { ...next, feedback } : next);
    } catch (e) {
      setFeedbackError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }
  const baseline = view?.trials[0]?.settings ?? {};

  return <Drawer open={reference !== null} title="Experiment record" onClose={onClose}>
    {error ? <p role="alert">{error}</p> : view === undefined ? <p>Loading the trial ledger…</p> : !view ? <p>No linked trials are recorded yet.</p> : (
      <div className="grid gap-3">
        <div className="flex flex-wrap items-start justify-between gap-2"><Summary row={view.summary} /><Button size="sm" variant="outline" onClick={() => exportExperiment(view)}>Export evidence</Button></div>
        <Card flat className="grid gap-1 p-2">
          <label className="text-xs font-semibold" htmlFor="experiment-feedback">Research feedback</label>
          <textarea id="experiment-feedback" className="min-h-16 resize-y border border-border bg-s1 p-2 text-xs" maxLength={1000} value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Record what to keep, retry or change" />
          {feedbackError ? <p role="alert" className="text-xs text-danger-ink">{feedbackError}</p> : null}
          <Button size="sm" variant="outline" className="justify-self-end" loading={saving} disabled={draft.trim() === (view.feedback ?? '')} onClick={() => void saveFeedback(view)}>Save feedback</Button>
        </Card>
        {view.trials.length < view.summary.attempts ? <p className="text-xs text-lo">Showing {view.trials.length} of {view.summary.attempts} trials.</p> : null}
        {view.trials.map((trial, index) => {
          const changes = Object.entries(trial.settings ?? {}).filter(([k, value]) => index === 0 || JSON.stringify(baseline[k as keyof typeof baseline]) !== JSON.stringify(value));
          return <Card key={trial.id} className="grid gap-1 p-3">
            <p className="flex flex-wrap gap-2 text-xs"><Badge variant="neutral">{trial.state}</Badge> {trial.origin} · {trial.alphaId ?? trial.id} · {time(trial.updatedAt)}</p>
            <code className="break-all text-xs">{trial.expression}</code>
            {trial.hypothesis ? <p className="text-xs">Hypothesis · {trial.hypothesis}</p> : null}
            {trial.stage ? <p className="text-xs">{trial.stage}{trial.specVersion != null ? ` · spec v${trial.specVersion}` : ''}{trial.rejectGate ? ` · stopped at ${trial.rejectGate}` : ''}</p> : null}
            {trial.parentTrialId ? <p className="break-all text-xs text-lo">Parent trial · {trial.parentTrialId}</p> : null}
            {Array.isArray(trial.fields) && trial.fields.length ? <p className="text-xs">Fields · {trial.fields.join(', ')}</p> : null}
            <p className="text-xs">IS Sharpe {sharpe(trial.isSharpe)} · OS Sharpe {sharpe(trial.osSharpe)} · IS fitness {sharpe(trial.fitness)}</p>
            {changes.length ? <p className="break-words text-xs text-lo">{index ? 'Changed settings' : 'Baseline settings'} · {changes.map(([k, v]) => `${k} ${JSON.stringify(v)}`).join(' · ')}</p> : <p className="text-xs text-lo">Same settings as baseline</p>}
            {trial.error?.message ? <p className="text-xs text-danger-ink">{trial.error.message}</p> : null}
          </Card>;
        })}
      </div>
    )}
  </Drawer>;
}

function Summary({ row }: { row: ExperimentSummary }) {
  return <div className="min-w-0">
    <p className="truncate text-sm text-hi" title={row.title}>{row.title}</p>
    <p className="text-xs text-lo">{row.attempts} recorded tries · {row.done} finished · {row.failed} failed · {row.attempts - row.uniqueRequests} repeated requests · best IS Sharpe {sharpe(row.bestIsSharpe)}</p>
    <p className="text-xs text-lo">{row.id.startsWith('family:') ? 'Inferred family' : row.id.startsWith('campaign:') ? 'Campaign' : 'Recorded batch'} · {row.families} expression families · {time(row.updatedAt)}</p>
  </div>;
}

// The Wilson lower bound ranks completion evidence conservatively in small samples.
function reliability(row: ExperimentSummary) {
  const n = row.done + row.failed;
  if (!n) return 0;
  const p = row.done / n;
  const z = 1.96;
  return (p + z * z / (2 * n) - z * Math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))) / (1 + z * z / n);
}

export function ExperimentHistory() {
  const [families, setFamilies] = useState(false);
  const [order, setOrder] = useState('recent');
  const [rows, setRows] = useState<ExperimentSummary[] | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    api.experiments().then((result) => { if (active) setRows(result); })
      .catch((e) => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, []);
  const sorted = [...(rows ?? [])].sort((a, b) => {
    if (order === 'reliable') return reliability(b) - reliability(a) || b.updatedAt - a.updatedAt;
    if (order === 'sharpe') return (b.bestIsSharpe ?? -Infinity) - (a.bestIsSharpe ?? -Infinity) || b.updatedAt - a.updatedAt;
    return b.updatedAt - a.updatedAt;
  });
  return <div className="grid gap-2">
    <div className="flex gap-2">
      <Button size="sm" variant={families ? 'outline' : 'accent'} onClick={() => setFamilies(false)}>Experiments</Button>
      <Button size="sm" variant={families ? 'accent' : 'outline'} onClick={() => setFamilies(true)}>Alpha family scorecards</Button>
    </div>
    {families ? <FamilyScores onOpen={setSelected} /> : <>
    <NativeSelect className="w-auto justify-self-end" aria-label="Experiment ranking" value={order} onChange={(e) => setOrder(e.target.value)}>
      <option value="recent">Most recent</option><option value="reliable">Completion reliability</option><option value="sharpe">Best IS Sharpe</option>
    </NativeSelect>
    <p className="text-xs text-lo">Recorded batches and inferred families from unfiled trials. Reviewing a group leaves the original hypothesis records intact.</p>
    {error ? <p role="alert">{error}</p> : rows == null ? <p>Reading the trial ledger…</p> : rows.length === 0 ? <p>No unfiled experiment groups yet.</p> : sorted.map((row) => (
      <div key={row.id} className="flex items-start justify-between gap-3 border-b border-border py-2">
        <div><Summary row={row} />{order === 'reliable' && row.done + row.failed > 0 ? <p className="text-xs text-lo">Completion lower bound {Math.round(reliability(row) * 100)}% · 95% Wilson interval</p> : null}</div>
        <Button size="sm" variant="outline" onClick={() => setSelected(row.id)}>Review</Button>
      </div>
    ))}
    </>}
    <ExperimentDrawer reference={selected} onClose={() => setSelected(null)} />
  </div>;
}

function FamilyScores({ onOpen }: { onOpen: (id: string) => void }) {
  const [rows, setRows] = useState<AlphaFamilyScore[] | null>(null);
  const [error, setError] = useState('');
  const [scope, setScope] = useState('');
  const [minimum, setMinimum] = useState(3);
  const [limit, setLimit] = useState(30);
  useEffect(() => {
    let active = true;
    api.alphaFamilyScores().then((result) => { if (active) setRows(result); })
      .catch((e) => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, []);
  const scopeName = (value: string) => {
    const [type, region, delay, universe] = JSON.parse(value) as [string, string | null, number | null, string | null];
    return [type, region, delay == null ? null : `D${delay}`, universe].filter(Boolean).join(' · ');
  };
  const rate = (row: AlphaFamilyScore) => 100 * row.positiveOs / Math.max(1, row.attempts);
  const scores = (rows ?? []).filter((row) => (!scope || row.scope === scope) && row.osSamples >= minimum)
    .sort((a, b) => rate(b) - rate(a) || (b.medianOsSharpe ?? -Infinity) - (a.medianOsSharpe ?? -Infinity) || b.osSamples - a.osSamples);
  return <Card className="grid min-w-0 gap-2 p-3">
    <div className="flex flex-wrap gap-2">
      <NativeSelect className="w-auto" aria-label="Family scope" value={scope} onChange={(e) => { setScope(e.target.value); setLimit(30); }}>
        <option value="">All scopes</option>
        {[...new Set((rows ?? []).map((row) => row.scope))].sort().map((key) => <option key={key} value={key}>{scopeName(key)}</option>)}
      </NativeSelect>
      <NativeSelect className="w-auto" aria-label="Minimum OS observations" value={minimum} onChange={(e) => { setMinimum(Number(e.target.value)); setLimit(30); }}>
        <option value={0}>Include unmeasured families</option><option value={3}>At least 3 OS alphas</option><option value={10}>At least 10 OS alphas</option>
      </NativeSelect>
    </div>
    <p className="text-xs text-lo">Families rank by positive out-of-sample alphas per 100 recorded attempts. A repeated alpha counts once in OS evidence. Attempts include retries and unfinished work.</p>
    {error ? <p role="alert">{error}</p> : rows == null ? <p>Reading family evidence…</p> : !scores.length ? <p>No families match this evidence filter.</p> : <>
      <div className="overflow-x-auto"><table className="w-full text-left text-xs">
        <thead><tr><th className="p-2">Family example</th><th>Attempts / unique</th><th>Completed</th><th>OS positive / measured</th><th>Median OS Sharpe</th><th>Positive OS / 100 attempts</th></tr></thead>
        <tbody>{scores.slice(0, limit).map((row) => <tr key={row.exampleTrial} className="border-t border-border">
          <td className="max-w-72 p-2"><button type="button" onClick={() => onOpen(row.exampleTrial)} className="block max-w-full truncate text-accent-ink" title={row.expression}>{row.expression}</button><span className="text-lo">{scopeName(row.scope)}</span></td>
          <td>{row.attempts} / {row.uniqueRequests}</td><td>{row.completed}</td><td>{row.positiveOs} / {row.osSamples}</td>
          <td>{sharpe(row.medianOsSharpe)}</td><td>{row.osSamples ? rate(row).toFixed(1) : '—'}</td>
        </tr>)}</tbody>
      </table></div>
      {scores.length > limit ? <Button size="sm" variant="outline" onClick={() => setLimit((n) => n + 30)}>Show more</Button> : null}
    </>}
  </Card>;
}
