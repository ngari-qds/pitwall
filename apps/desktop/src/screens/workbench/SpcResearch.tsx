import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button, Callout, Card, Checkbox, Field, Input, NativeSelect, Textarea } from '@pitwall/ui';
import { ArrowRight, BookOpen, FileCheck2, Globe2, Play, RefreshCw, ShieldCheck, Sparkles } from 'lucide-react';
import { api, errorMessage, inTauri, type SpcRemoteCoverage, type SpcView } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';

type Overview = Awaited<ReturnType<typeof api.spcOverview>>;
type EligibleModels = { models: { provider: string; model: string; brainModel: string }[]; webModelCount: number };
type Coverage = SpcRemoteCoverage;
type ActivePrompt = { id: string; name: string; weight: string | number; model: string; frequency: string; legacy: boolean; countsForCoverage: boolean };
type Audit = { report: { summary?: string; gaps?: string; sources?: { title: string; finding: string; url: string }[] }; searches: number; listings: number };
type Review = { ready: boolean; modelAccepted: boolean; coverage: Coverage; overlap: number; uniqueAdded: number; newSegments: string[]; sameSide: number | null;
  directionFlips: number; confidenceGrades: number; longs: number; shorts: number; confidenceDrift: number | null; netExposure: number; evidence: Audit | null; model: string };

const command = <T,>(action: string, input: object = {}) => invoke<T>('spc_studio', { action, input });
const pct = (v: number | null) => v == null ? '—' : new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 1 }).format(v);

const STAGES: Record<string, string> = {
  portfolio: 'Refreshing BRAIN coverage', draft: 'Writing and reviewing the draft', save: 'Saving the revision',
  run: 'Running the prompt with web search', pair: 'Running grounded samples', pipeline: 'Running grounded samples',
  evidence: 'Verifying evidence and listings', review: 'Checking readiness',
  weight: 'Saving the reviewed weight', submit: 'Submitting to BRAIN', sector: 'Saving the sector',
};

export function SpcResearch({ openRequest = null }: { openRequest?: { id: string } | null }) {
  const [overview, setOverview] = useState<Overview>();
  const [idea, setIdea] = useState('');
  const [houseRules, setHouseRules] = useRemembered('spc.studio.houseRules', '');
  const [edited, setEdited] = useState('');
  const [draft, setDraft] = useState<SpcView | null>(null);
  const [model, setModel] = useState('');
  const [eligible, setEligible] = useState<EligibleModels>();
  const [modelError, setModelError] = useState('');
  const [modelRefresh, setModelRefresh] = useState(0);
  const [activePrompts, setActivePrompts] = useState<ActivePrompt[]>([]);
  const [coverage, setCoverage] = useState<Coverage>();
  const [coverageError, setCoverageError] = useState('');
  const [review, setReview] = useState<Review>();
  const [audit, setAudit] = useState<Audit>();
  const [weight, setWeight] = useState('0.00');
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [errorStage, setErrorStage] = useState('');
  const handledRequest = useRef<typeof openRequest | undefined>(undefined);
  const models = eligible?.models ?? [];
  const choices = overview?.prompts.filter((p) => p.prompt.source === 'research-studio' || p.prompt.id === openRequest?.id || p.prompt.id === draft?.prompt.id) ?? [];
  const exact = models.find((m) => JSON.stringify([m.provider, m.model]) === model);
  const loading = Boolean(busy);
  const dirty = draft != null && edited.trim() !== draft.prompt.promptText;

  const select = useCallback((next: SpcView | null) => {
    setDraft(next);
    setEdited(next?.prompt.promptText ?? '');
    setWeight(next?.prompt.weight.toFixed(2) ?? '0.00');
    setReview(undefined);
    setAudit(undefined);
    setConfirmed(false);
  }, []);

  // Wait for the active job before switching to an incoming draft from the SPC prompts tab.
  useEffect(() => {
    if (loading || handledRequest.current === openRequest) return;
    let current = true;
    void api.spcOverview().then((data) => {
      if (!current) return;
      handledRequest.current = openRequest;
      setOverview(data);
      if (openRequest) select(data.prompts.find((p) => p.prompt.id === openRequest.id) ?? null);
    }, (cause) => { if (current) setError(errorMessage(cause)); });
    return () => { current = false; };
  }, [loading, openRequest, select]);

  const needsModels = draft !== null;
  useEffect(() => {
    if (!inTauri || !needsModels) return;
    let current = true;
    setEligible(undefined);
    setModelError('');
    void command<EligibleModels>('models').then((list) => {
      if (!current) return;
      setEligible(list);
      setModel((selected) => {
        const encode = (m: EligibleModels['models'][number]) => JSON.stringify([m.provider, m.model]);
        if (list.models.some((m) => encode(m) === selected)) return selected;
        const previous = list.models.find((m) => m.model === draft?.prompt.modelVersion);
        const preferred = previous ?? (list.models.length === 1 ? list.models[0] : undefined);
        return preferred ? encode(preferred) : '';
      });
    }, (cause) => { if (current) setModelError(errorMessage(cause)); });
    return () => { current = false; };
  }, [needsModels, modelRefresh]);

  async function work(action: string) {
    const id = draft?.prompt.id;
    let stage = action;
    setBusy(action);
    setError('');
    try {
      switch (action) {
        case 'portfolio':
          setCoverageError('');
          const book = await command<{ coverage: Coverage; activePrompts: ActivePrompt[] }>(action);
          setCoverage(book.coverage);
          setActivePrompts(book.activePrompts);
          break;
        case 'draft': {
          const next = await command<SpcView>(action, { idea, houseRules });
          select(next);
          void api.spcOverview().then(setOverview).catch(() => undefined);
          break;
        }
        case 'save': {
          if (!draft) return;
          const next = await api.spcSave({ ...draft.prompt, promptText: edited.trim(), weight: 0 });
          select(next);
          void api.spcOverview().then(setOverview).catch(() => undefined);
          break;
        }
        case 'run':
        case 'pair':
        case 'pipeline': {
          if (!exact) return;
          setReview(undefined);
          setAudit(undefined);
          setConfirmed(false);
          const next = await command<SpcView>(action === 'pipeline' ? 'resume_pair' : action, { id, provider: exact.provider, model: exact.model });
          setDraft(next);
          void api.spcOverview().then(setOverview).catch(() => undefined);
          if (action === 'pipeline') {
            setBusy(stage = 'evidence');
            setAudit(await command<Audit>('evidence', { id, reuse: true }));
            setBusy(stage = 'review');
            const report = await command<Review>('review', { id });
            setReview(report);
            setCoverage(report.coverage);
          }
          break;
        }
        case 'evidence':
          setAudit(await command<Audit>(action, { id }));
          setReview(undefined);
          setConfirmed(false);
          break;
        case 'review': {
          const report = await command<Review>(action, { id });
          setReview(report);
          setCoverage(report.coverage);
          setAudit(report.evidence ?? undefined);
          setConfirmed(false);
          break;
        }
        case 'weight':
          setDraft(await command<SpcView>(action, { id, weight: Number(weight), confirmed }));
          setConfirmed(false);
          break;
        case 'submit':
          if (!id || !confirmed) return;
          await api.spcSubmitLive(id, true);
          const data = await api.spcOverview();
          setOverview(data);
          select(data.prompts.find((p) => p.prompt.id === id) ?? null);
      }
    } catch (cause) {
      if (action === 'portfolio') setCoverageError(errorMessage(cause));
      else { setError(errorMessage(cause)); setErrorStage(STAGES[stage]); }
      if (draft && ['run', 'pair', 'pipeline'].includes(action)) {
        const data = await api.spcOverview().catch(() => null);
        if (data) {
          setOverview(data);
          setDraft(data.prompts.find((item) => item.prompt.id === id) ?? draft);
        }
      }
    } finally { setBusy(''); }
  }

  const weightValid = /^(?:0(?:\.\d{1,2})?|1(?:\.0{1,2})?)$/.test(weight);
  const canRun = !!exact && !dirty && !loading && draft?.prompt.status !== 'submitted';
  return <div className="grid h-full min-h-0 content-start gap-2 overflow-auto pb-3 lg:grid-cols-[minmax(16rem,23rem)_minmax(0,1fr)]">
    <Card className="grid min-w-0 gap-2 p-3 lg:col-span-2">
      <div className="flex flex-wrap items-center justify-between gap-2"><h2 className="font-semibold">SPC Research Studio</h2>
        {loading ? <p className="text-xs text-accent-ink" role="status">{STAGES[busy]} · runs in the background</p> : null}</div>
      <ol className="grid gap-1 text-xs sm:grid-cols-4">
        {([[BookOpen, 'Draft', !!draft], [Play, 'Grounded samples', !!draft?.check?.positions.length], [ShieldCheck, 'Evidence', !!audit], [FileCheck2, 'Weight & submit', !!review?.ready]] as const).map(([Icon, label, done]) =>
          <li key={label} className={`flex items-center gap-2 rounded border border-border px-2 py-1.5 ${done ? 'bg-s2 text-accent-ink' : 'text-md'}`}><Icon size={14} aria-hidden />{label}{done ? <span className="ml-auto" aria-label="Complete">✓</span> : null}</li>)}
      </ol>
    </Card>
    <div className="grid min-w-0 content-start gap-3">
      <Card className="order-2 grid gap-2 p-3">
        <div className="flex flex-wrap items-center justify-between gap-2"><h2 className="font-semibold">BRAIN portfolio</h2>
          <Button size="sm" variant="outline" loading={busy === 'portfolio'} disabled={!inTauri || loading} onClick={() => void work('portfolio')}><RefreshCw size={14} aria-hidden /> Refresh</Button></div>
        {coverageError ? <Callout tone="danger" title={coverage ? 'Refresh failed · showing the previous result' : 'Coverage could not be refreshed'}>{coverageError}</Callout> : null}
        {coverage ? <>
          <p className="text-xs text-md">{coverage.reviewed} BRAIN submissions · {coverage.activeSubmissions} active with positive weight · {coverage.usableSamples} current samples counted</p>
          <p className="text-xs text-md">{coverage.uniqueInstruments} instruments · {Object.keys(coverage.segments).length}/14 segments · {coverage.unclassifiedInstruments} without a known sector</p>
          {coverage.legacyActive || coverage.missingSamples || coverage.unrecognizedSamples ? <p className="text-xs text-md">Excluded from comparison among active submissions · {coverage.legacyActive} legacy · {coverage.missingSamples} missing a sample · {coverage.unrecognizedSamples} failed current sample checks.</p> : null}
          <div className="flex flex-wrap gap-1">{Object.entries(coverage.segments).map(([segment, count]) =>
            <span key={segment} className="rounded border border-border px-2 py-1 text-xs">{segment} · {count}</span>)}</div>
        </> : null}
        {activePrompts.length ? <details><summary className="cursor-pointer text-xs text-md">Active prompt inventory</summary>
          <ul className="grid max-h-52 gap-1 overflow-auto pt-2 text-xs">
            {activePrompts.map((prompt) => <li key={prompt.id} className="border-t border-border py-1">
              <span className="block break-words">{prompt.name}</span>
              <span className="text-md">{prompt.model} · {prompt.frequency} · weight {prompt.weight}{prompt.legacy ? ' · Legacy sample' : !prompt.countsForCoverage ? ' · Sample unavailable for comparison' : ''}</span>
            </li>)}
          </ul>
        </details> : null}
      </Card>
      <Card className="grid min-w-0 gap-2 p-3">
        <h2 className="font-semibold">Research brief</h2>
        <Field label="Research idea"><Textarea rows={3} maxLength={1000} value={idea} onChange={(event) => setIdea(event.target.value)} /></Field>
        <details><summary className="cursor-pointer text-xs text-md">House rules</summary>
          <Textarea aria-label="House rules" rows={4} maxLength={1000} value={houseRules} onChange={(event) => setHouseRules(event.target.value)} />
        </details>
        <Button size="sm" variant="accent" loading={busy === 'draft'} disabled={!inTauri || loading || !idea.trim()} onClick={() => void work('draft')}><Sparkles size={14} aria-hidden /> Write and review draft</Button>
        <Field label="Saved research drafts">
          <NativeSelect disabled={loading} value={draft?.prompt.id ?? ''} onChange={(event) => select(choices.find((choice) => choice.prompt.id === event.target.value) ?? null)}>
            <option value="">Choose draft</option>
            {choices.map((choice) => <option key={choice.prompt.id} value={choice.prompt.id}>{choice.prompt.name}</option>)}
          </NativeSelect>
        </Field>
      </Card>
    </div>
    <div className="grid min-w-0 content-start gap-3">
      {error ? <Callout tone="danger" title={errorStage || 'Research Studio'}>{error}</Callout> : null}
      {draft ? <>
        <Card className="grid min-w-0 gap-2 p-3">
          <h2 className="font-semibold">{draft.prompt.name}</h2>
          <p className="text-xs text-md">{draft.prompt.status} · {draft.prompt.frequency} · saved weight {draft.prompt.weight.toFixed(2)}</p>
          {draft.reviewed?.map((note) => <p key={note} className="text-xs text-md" role="status">{note}</p>)}
          <details><summary className="cursor-pointer text-xs">Read the reviewed prompt</summary>
            <Textarea aria-label="Reviewed prompt" rows={8} maxLength={10000} value={edited}
              readOnly={draft.prompt.status === 'submitted'} onChange={(event) => setEdited(event.target.value)} />
            {dirty ? <Button size="sm" variant="outline" disabled={loading || !edited.trim()} onClick={() => void work('save')}>Save revision at zero weight</Button> : null}
          </details>
          <div className="grid gap-2 border-t border-border pt-2"><div className="flex flex-wrap items-end gap-2"><div className="min-w-0 flex-1">
          <Field label="BRAIN-listed web model">
            <NativeSelect disabled={loading || !models.length} value={model} onChange={(event) => setModel(event.target.value)}>
              <option value="">Choose provider and model</option>
              {models.map((m) => { const value = JSON.stringify([m.provider, m.model]); return <option key={value} value={value}>{m.provider} · {m.model}</option>; })}
            </NativeSelect>
          </Field></div>
            <Button size="sm" variant="outline" disabled={loading || !inTauri} onClick={() => { setError(''); setModelRefresh((n) => n + 1); }}><RefreshCw size={14} aria-hidden /> Refresh models</Button></div>
            <p className="text-xs text-md" role="status">{modelError ? `Could not check BRAIN’s model list. ${modelError}`
              : !eligible ? 'Checking the current BRAIN model list…'
              : exact ? `BRAIN model ID · ${exact.brainModel}`
              : models.length ? `${models.length} compatible model${models.length === 1 ? '' : 's'}`
              : eligible.webModelCount ? 'Your connected web models do not match any exact versions on BRAIN’s current SPC form.'
              : 'Connect a web-enabled model in Settings → AI & crew, then refresh.'}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2 border-t border-border pt-2">
            <Button size="sm" variant="accent" disabled={!canRun} loading={['pipeline', 'evidence', 'review'].includes(busy)} onClick={() => void work('pipeline')}><Play size={14} aria-hidden /> Run and review</Button>
            <p className="text-xs text-md">Continues from the saved samples and runs any remaining checks.</p>
          </div>
          <details className="text-xs"><summary className="cursor-pointer text-md">Run individual steps</summary><div className="mt-2 flex flex-wrap gap-2">
            <Button size="sm" variant="outline" disabled={!canRun} loading={busy === 'run'} onClick={() => void work('run')}><Globe2 size={14} aria-hidden /> Run one sample</Button>
            <Button size="sm" variant="outline" disabled={!canRun} loading={busy === 'pair'} onClick={() => void work('pair')}>Run grounded pair</Button>
            <Button size="sm" variant="outline" disabled={dirty || loading} loading={busy === 'evidence'} onClick={() => void work('evidence')}>Verify evidence and listings</Button>
            <Button size="sm" variant="outline" disabled={dirty || loading} loading={busy === 'review'} onClick={() => void work('review')}>Review readiness</Button>
          </div></details>
          {draft.check ? <p className="text-xs text-md">{draft.check.positions.length} positions · {draft.check.problems.length} validation issues{draft.lastRun ? ` · ${draft.lastRun.searches} web searches` : ''}</p> : null}
          {draft.instruments.length ? <details><summary className="cursor-pointer text-xs">Review instrument sectors</summary>
            <div className="grid max-h-60 gap-1 overflow-auto">
              {draft.instruments.map((position) => <label key={position.isin} className="grid grid-cols-2 items-center gap-2 text-xs">
                <span>{position.ticker} · {position.mic}</span>
                <NativeSelect aria-label={`Sector for ${position.ticker}`} value={position.sector ?? ''} disabled={loading}
                  onChange={async (event) => {
                    const sector = event.target.value;
                    if (!sector) return;
                    setBusy('sector');
                    try {
                      setDraft(await command<SpcView>('sector', { id: draft.prompt.id, isin: position.isin, sector }));
                      setReview(undefined);
                      setConfirmed(false);
                    } catch (cause) { setError(errorMessage(cause)); } finally { setBusy(''); }
                  }}>
                  <option value="">Unclassified</option>
                  {overview?.sectors.map((sector) => <option key={sector}>{sector}</option>)}
                </NativeSelect>
              </label>)}
            </div>
          </details> : null}
          {draft.prompt.outputJson ? <details><summary className="cursor-pointer text-xs">Inspect sample output</summary>
            <pre className="max-h-72 overflow-auto whitespace-pre-wrap break-words text-xs">{draft.prompt.outputJson}</pre>
          </details> : null}
        </Card>
        {audit ? <Card className="grid min-w-0 gap-2 p-3">
          <h2 className="font-semibold">Evidence to review</h2>
          <p className="text-xs text-md">{audit.listings} verified listings across both runs · {audit.searches} evidence searches</p>
          <p className="text-xs">{audit.report.summary}</p>
          {audit.report.gaps ? <p className="text-xs text-gold-ink">{audit.report.gaps}</p> : null}
          <ul className="grid max-h-72 gap-2 overflow-auto text-xs">
            {(audit.report.sources ?? []).map((source, index) => <li key={index} className="border-t border-border pt-1">
              {source.url.startsWith('https://') ? <a href={source.url} target="_blank" rel="noreferrer" className="break-words text-accent-ink underline">{source.title || source.url}</a> : <span>{source.title}</span>}
              <p className="text-md">{source.finding}</p>
            </li>)}
          </ul>
        </Card> : null}
        {review ? <Card className="grid min-w-0 gap-2 p-3">
          <h2 className="font-semibold">{review.ready ? 'Ready for source review and weight' : 'Readiness checks incomplete'}</h2>
          {!review.modelAccepted ? <p className="text-xs text-gold-ink">BRAIN does not currently list this exact model.</p> : null}
          <p className="text-xs text-md">{review.model} · {pct(review.sameSide)} same-side agreement · {review.directionFlips} flips · {pct(review.confidenceDrift)} confidence drift · {pct(review.netExposure)} net exposure</p>
          <p className="text-xs text-md">{review.longs} long · {review.shorts} short · {review.confidenceGrades} confidence grades</p>
          <p className="text-xs text-md">{review.uniqueAdded} new instruments · {review.overlap} shared · {review.newSegments.length ? `Segments absent from classified samples: ${review.newSegments.join(', ')}` : 'No newly covered segments'}</p>
          {draft.prompt.source === 'research-studio' ? <>
          <Field label="Portfolio weight"><Input value={weight} inputMode="decimal" onChange={(event) => { setWeight(event.target.value); setConfirmed(false); }} /></Field>
          <Checkbox checked={confirmed} onChange={(event) => setConfirmed(event.target.checked)} label="I reviewed the sources and approve this weight" />
          <div className="flex flex-wrap gap-2">
            <Button size="sm" disabled={dirty || !review.ready || !confirmed || loading || !weightValid || draft.prompt.status === 'submitted'} onClick={() => void work('weight')}>Save reviewed weight</Button>
            <Button size="sm" variant="outline" disabled={dirty || !review.ready || !confirmed || loading || Number(weight) !== draft.prompt.weight || draft.prompt.status !== 'tested'} onClick={() => void work('submit')}>Submit to BRAIN <ArrowRight size={14} aria-hidden /></Button>
          </div></> : <p className="text-xs text-md">Manage this draft’s weight in SPC prompts.</p>}
        </Card> : null}
      </> : <Card className="grid gap-2 p-4"><h3 className="font-semibold">Start with a hypothesis</h3><p className="text-sm text-md">Describe a measurable signal and the universe where it should work. Studio turns it into a validation-first prompt. Pick an exact BRAIN-listed model after saving the draft.</p></Card>}
    </div>
  </div>;
}
