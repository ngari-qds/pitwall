import { SpcRemotePanel } from './SpcRemotePanel';
import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect, StepNav, Stepper, Textarea, cn } from '@pitwall/ui';
import { AlertTriangle, CheckCircle2, ClipboardCopy, Play, Plus, Save, SearchCheck, Sparkles, Trash2, XCircle } from 'lucide-react';
import toast from '../../lib/toast';
import { invoke } from '@tauri-apps/api/core';
import { api, errorMessage, inTauri, type SpcInstrument, type SpcOverview, type SpcPromptDraft, type SpcRemote, type SpcRunRecord, type SpcView } from '../../ipc';
import { useCrew } from '../../components/AiNotice';

type Step = 'prompt' | 'run' | 'submit';

const STATUS: Record<string, { label: string; variant: 'neutral' | 'accent' | 'success' }> = {
  draft: { label: 'draft', variant: 'neutral' },
  tested: { label: 'tested', variant: 'accent' },
  submitted: { label: 'submitted', variant: 'success' },
};

const EMPTY: SpcPromptDraft = { id: null, name: '', thesis: '', promptText: '', region: null, sector: null, frequency: 'Weekly', weight: 0.5 };

const CHAT_SERVICES = [
  { id: 'chatgpt', label: 'ChatGPT', url: 'https://chatgpt.com/' },
  { id: 'claude', label: 'Claude', url: 'https://claude.ai/new' },
  { id: 'gemini', label: 'Gemini', url: 'https://gemini.google.com/app' },
] as const;

function openChat(service: (typeof CHAT_SERVICES)[number], prompt: string) {
  copy('Prompt', prompt);
  if (inTauri) void invoke('open_spc_chat', { service: service.id }).catch((e) => toast.error(errorMessage(e)));
  else window.open(service.url, '_blank', 'noopener,noreferrer');
}

function exactSample(source: string | null | undefined) {
  if (!source) return false;
  try {
    const value: unknown = JSON.parse(source);
    return Array.isArray(value) && value.length > 0 && value.every((row) =>
      row && typeof row === 'object' && Object.keys(row).length === 7
      && ['company_name', 'ticker', 'isin', 'mic'].every((key) => typeof row[key] === 'string')
      && Number.isSafeInteger(row.investment_horizon)
      && Number.isFinite(row.confidence_score) && Number.isFinite(row.return_prediction));
  } catch { return false; }
}

/** How a listing check reads, in a word and an icon. */
function Listing({ i }: { i: SpcInstrument }) {
  const [Icon, tone, word, fallback] =
    i.listing === 'listed'
      ? [CheckCircle2, 'text-success-ink', 'Listed', 'Listed on the exchange named']
      : i.listing === 'otherExchange'
        ? [AlertTriangle, 'text-gold-ink', 'On another exchange', 'Listed, but not on the exchange named']
        : i.listing === 'tickerMismatch'
          ? [AlertTriangle, 'text-danger-ink', 'Ticker mismatch', 'This venue reports a different ticker for the ISIN']
        : i.listing === 'notFound'
          ? [XCircle, 'text-danger-ink', 'Not found', 'No security with this ISIN']
          : [null, 'text-lo', i.listing ? 'Not answered' : 'Not checked', i.listing ? 'The check could not answer for this one' : 'Not checked yet'];
  return (
    <span className={cn('inline-flex', tone)} title={i.listingDetail ?? fallback} aria-label={word}>
      {Icon ? <Icon className="h-3.5 w-3.5" aria-hidden="true" /> : i.listing ? '?' : '·'}
    </span>
  );
}

function copy(label: string, text: string) {
  navigator.clipboard
    .writeText(text)
    .then(() => toast.success(`${label} copied`, { id: 'spc-copy' }))
    .catch(() => toast.error('Copying was blocked; select the text and copy it by hand'));
}

/** One field of the competition's form, ready to copy. */
function CopyRow({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="grid min-w-0 grid-cols-[9rem_minmax(0,1fr)_auto] items-start gap-2 border-b border-border py-1.5 last:border-0">
      <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{label}</span>
      <span className={cn('min-w-0 max-h-24 overflow-y-auto whitespace-pre-wrap break-words text-xs text-hi', mono && 'font-data')}>{value || '—'}</span>
      <Button size="sm" variant="ghost" disabled={!value} onClick={() => copy(label, value)} aria-label={`Copy ${label}`}>
        <ClipboardCopy className="h-3.5 w-3.5" aria-hidden="true" />
      </Button>
    </div>
  );
}

/** Shared SPC draft, validation and submission workspace for Workbench and Portfolio. */
export function SpcBench({ competition = false, onReadiness }: { competition?: boolean; onReadiness?: (id: string) => void } = {}) {
  const [remote, setRemote] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const [o, setO] = useState<SpcOverview | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [draft, setDraft] = useState<SpcPromptDraft>(EMPTY);
  const [step, setStep] = useState<Step>('prompt');
  const [busy, setBusy] = useState<string | null>(null);
  const [guidance, setGuidance] = useState('');
  const [region, setRegion] = useState('');
  const [sector, setSector] = useState('');
  const [pasted, setPasted] = useState('');
  const [model, setModel] = useState('');
  const [version, setVersion] = useState('');
  const [runProvider, setRunProvider] = useState('');
  const [runModel, setRunModel] = useState('');
  const [history, setHistory] = useState<SpcRunRecord[]>([]);
  const modelList = useId();
  const [search, setSearch] = useState(true);
  const [figiKey, setFigiKey] = useState('');
  const [form, setForm] = useState<SpcRemote['form'] | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [formAttempt, setFormAttempt] = useState(0);

  const load = useCallback(() => {
    api.spcOverview().then((next) => {
      setO((previous) => ({
        ...next,
        prompts: next.prompts.map((view) => {
          const latest = previous?.prompts.find((candidate) => candidate.prompt.id === view.prompt.id && candidate.prompt.updatedAt === view.prompt.updatedAt);
          if (!latest) return view;
          return {
            ...view,
            lastRun: latest.lastRun,
            stability: latest.stability,
            reviewed: latest.reviewed,
            check: view.check && latest.check ? { ...view.check, warnings: [...new Set([...view.check.warnings, ...latest.check.warnings])] } : view.check,
          };
        }),
      }));
    }).catch((e) => toast.error(errorMessage(e)));
  }, []);
  useEffect(load, [load]);
  const needsForm = competition || step !== 'prompt';
  useEffect(() => {
    if (!needsForm) return;
    let live = true;
    setFormError(null);
    api.spcRemote(0).then((response) => { if (live) setForm(response.form); })
      .catch((e) => { if (live) setFormError(errorMessage(e)); });
    return () => { live = false; };
  }, [needsForm, formAttempt]);

  const current: SpcView | null = useMemo(() => o?.prompts.find((p) => p.prompt.id === selected) ?? null, [o, selected]);
  const updatedAt = current?.prompt.updatedAt;
  useEffect(() => {
    setHistory([]);
    if (!selected || step !== 'run') return;
    let alive = true;
    api.spcRunHistory(selected).then((runs) => { if (alive) setHistory(runs); })
      .catch((e) => { if (alive) toast.error(errorMessage(e), { id: 'spc-history' }); });
    return () => { alive = false; };
  }, [selected, step, updatedAt]);
  const pick = (v: SpcView | null) => {
    setSelected(v?.prompt.id ?? null);
    setDraft(v ? { id: v.prompt.id, name: v.prompt.name, thesis: v.prompt.thesis, promptText: v.prompt.promptText, region: v.prompt.region, sector: v.prompt.sector, frequency: v.prompt.frequency, weight: v.prompt.weight } : EMPTY);
    setPasted('');
    setModel(v?.prompt.model ?? '');
    setVersion(v?.prompt.modelVersion ?? '');
    setConfirmed(false);
  };
  const kept = (v: SpcView) => {
    setO((x) => (x ? { ...x, prompts: [v, ...x.prompts.filter((p) => p.prompt.id !== v.prompt.id)] } : x));
    pick(v);
    load();
  };
  async function act(what: string, run: () => Promise<SpcView | void>, done?: string | ((v: SpcView) => string)) {
    setBusy(what);
    try {
      const v = await run();
      if (v) kept(v);
      const said = typeof done === 'function' ? (v ? done(v) : null) : done;
      if (said) toast.success(said, { id: 'spc' });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'spc' });
    } finally {
      setBusy(null);
    }
  }

  const { ai } = useCrew();
  const searching = search;
  const executionModels = o?.executionModels ?? [];
  const eligibleModels = executionModels.filter((choice) => !searching || choice.canSearch);
  const providers = [...new Set(eligibleModels.map((choice) => choice.provider))].sort();
  const providerModels = eligibleModels.filter((choice) => choice.provider === runProvider);
  const execution = runProvider
    ? providerModels.find((choice) => choice.model === runModel)
    : eligibleModels.find((choice) => choice.isDefault);
  const canSearch = execution?.canSearch ?? (!runProvider && !!o?.canSearch);
  const modelFamilies = form?.modelFamily?.choices ?? [];
  const modelOptions = modelFamilies.flatMap((family) => family.items);
  const savedModel = current?.prompt.modelVersion;
  const claudeModelKey = (model: string) => {
    const upstream = model.replace(/^us\.anthropic\./, '');
    return upstream.startsWith('claude-') ? upstream.replace(/-v1(?::0)?$/, '') : model;
  };
  const modelAccepted = !!savedModel && (modelOptions.some((item) => item.value === savedModel)
    || modelOptions.filter((item) => claudeModelKey(item.value) === claudeModelKey(savedModel)).length === 1);
  const rawSampleAccepted = exactSample(current?.prompt.outputJson);
  const c = o?.coverage;
  const dirty = !!current && (draft.name !== current.prompt.name || draft.thesis !== current.prompt.thesis || draft.promptText !== current.prompt.promptText || draft.region !== current.prompt.region || draft.sector !== current.prompt.sector || draft.frequency !== current.prompt.frequency || draft.weight !== current.prompt.weight);
  const check = current?.check;
  const rows: SpcInstrument[] = current?.instruments.length
    ? current.instruments
    : (check?.positions ?? []).map((p) => ({ isin: p.isin, ticker: p.ticker, mic: p.mic, company: p.company_name, confidence: p.confidence_score, horizon: p.investment_horizon, ret: p.return_prediction, sector: check?.sectors[p.isin] ?? null, listing: null, listingDetail: null }));
  const notFound = rows.filter((r) => r.listing === 'notFound').length;
  const checkedListings = rows.some((r) => r.listing);
  const wrongListings = rows.filter((row) => row.listing === 'otherExchange' || row.listing === 'tickerMismatch').length;
  const tooFew = !!current && ['rules', 'ai'].includes(current.prompt.source) && (check?.positions.length ?? 0) < 3;
  const steps = [
    { id: 'prompt', title: 'Prompt', summary: current ? `${current.chars.toLocaleString()} / 10,000 characters` : 'write or generate one', done: !!current },
    { id: 'run', title: 'Run & check', summary: check ? (check.problems.length ? `${check.problems.length} problem(s)` : `${check.positions.length} positions pass`) : 'not run yet', disabled: !current, done: !!check && !check.problems.length },
    { id: 'submit', title: 'Submit', summary: current?.prompt.status === 'submitted' ? 'submitted' : 'review and submit', disabled: !current || !check?.positions.length || check.problems.length > 0, done: current?.prompt.status === 'submitted' },
  ];

  if (remote) return <div className="grid h-full content-start gap-3 overflow-y-auto text-hi">
    <div><Button variant="outline" size="sm" onClick={() => setRemote(false)}>Back to prompt drafts</Button></div>
    <SpcRemotePanel />
  </div>;

  return (
    <div className="grid h-full min-h-0 gap-4 text-hi lg:grid-cols-[minmax(0,19rem)_minmax(0,1fr)]">
      <Card className="flex min-h-0 min-w-0 flex-col gap-3 p-4">
        <div className="grid gap-1.5">
          <Button variant="outline" size="sm" onClick={() => setRemote(true)}>View BRAIN submissions</Button>
          {competition ? <p className="text-xs text-md" role="status">{formError ? 'BRAIN forms are unavailable. Local drafts are available.' : modelOptions.length ? 'BRAIN submission form loaded' : form ? 'BRAIN returned no submission models' : 'Checking BRAIN access…'}</p> : null}
        </div>
        <div className="flex shrink-0 items-start justify-between gap-2">
          <h3 className="text-lg font-semibold text-hi">Prompt drafts</h3>
          <Button size="sm" variant="outline" onClick={() => { pick(null); setConfirmed(false);
    setStep('prompt'); }} title="Write one yourself">
            <Plus className="h-3.5 w-3.5" aria-hidden="true" /> New
          </Button>
        </div>
        {c ? (
          <div className="grid shrink-0 grid-cols-2 gap-x-3 gap-y-1 text-[11px] text-md">
            <span title="Different instruments across your prompts' passing outputs; the competition asks for 500">Instruments <b className={c.instruments >= 500 ? 'text-success-ink' : 'text-hi'}>{c.instruments}</b>/500</span>
            <span title="Estimates coverage from passing local samples with positive weight">Local segments <b className={c.segments.length >= 5 ? 'text-success-ink' : 'text-hi'}>{c.segments.length}</b>/5</span>
            <span title="The most prompts any one instrument is in; at most 20">Most shared <b className="text-hi">{c.mostShared?.[1] ?? 0}</b>/20</span>
            <span title="Prompts kept in the last 24 hours; the competition takes 50 a day">Today <b className="text-hi">{c.today}</b>/50</span>
          </div>
        ) : null}
        {c ? <p className="text-xs text-md">A segment counts when at least 10% of one prompt’s instruments belong to it. {c.segments.length ? c.segments.map(([s]) => s).join(', ') : 'Sector and region evidence will appear after a passing sample.'}</p> : null}
        <div className="grid min-w-0 shrink-0 grid-cols-[minmax(0,1fr)] gap-2 border-t border-border pt-3">
          <Input value={guidance} onChange={(e) => setGuidance(e.target.value)} maxLength={400} placeholder="Research hypothesis (optional)" aria-label="Research hypothesis" className="w-full min-w-0" />
          <div className="grid min-w-0 grid-cols-2 gap-2">
            <NativeSelect aria-label="Region" value={region} onChange={(e) => setRegion(e.target.value)} className="w-full min-w-0 text-xs">
              <option value="">Automatic region</option>
              {o?.regions.map((r) => <option key={r}>{r}</option>)}
            </NativeSelect>
            <NativeSelect aria-label="Sector" value={sector} onChange={(e) => setSector(e.target.value)} className="w-full min-w-0 text-xs">
              <option value="">Automatic sector</option>
              {o?.sectors.map((s) => <option key={s}>{s}</option>)}
            </NativeSelect>
          </div>
          <Button className="h-auto min-w-0 whitespace-normal py-2 text-center" size="sm" variant="accent" loading={busy === 'design'} disabled={busy !== null} onClick={() => act('design', () => api.spcDesign(guidance, region || null, sector || null), 'Research draft created').then(() => setStep('prompt'))}>Build validation-first prompt</Button>
          <Button className="h-auto min-w-0 whitespace-normal py-2 text-center" size="sm" variant="outline" loading={busy === 'generate'} disabled={busy !== null || !ai} onClick={() => act('generate', () => api.spcGenerate(guidance, region || null, sector || null)).then(() => setStep('prompt'))}>
            <Sparkles className="h-4 w-4 shrink-0" aria-hidden="true" /> Generate a distinct prompt with AI
          </Button>
          {!ai ? <p className="text-xs text-lo">Enable a text provider in Settings → AI &amp; crew to generate hypotheses with AI.</p> : null}
        </div>
        <ul className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] content-start gap-1.5 overflow-y-auto pr-1">
          {o && !o.prompts.length ? <li className="text-xs text-md">No prompts yet.</li> : null}
          {o?.prompts.map((v) => (
            <li key={v.prompt.id} className="min-w-0">
              <button type="button" onClick={() => { pick(v); setStep(v.check && !v.check.problems.length ? 'submit' : 'prompt'); }} className={cn('ah-focus-ring grid w-full min-w-0 gap-1 border p-2 text-left', v.prompt.id === selected ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}>
                <span className="flex min-w-0 items-center justify-between gap-2">
                  <span className="min-w-0 truncate text-sm text-hi">{v.prompt.name}</span>
                  <Badge variant={STATUS[v.prompt.status].variant}>{STATUS[v.prompt.status].label}</Badge>
                </span>
                <span className="truncate text-[11px] text-lo">
                  {[v.prompt.region, v.prompt.sector].filter(Boolean).join(' · ') || 'several segments'} · weight {v.prompt.weight.toFixed(2)} · {v.prompt.frequency}
                  {v.check?.positions.length ? ` · ${v.check.positions.length} names` : ''}
                </span>
              </button>
            </li>
          ))}
        </ul>
      </Card>

      <Stepper fill steps={steps} current={step} onChange={(id) => setStep(id as Step)}>
        <div className="flex h-full min-h-0 flex-col gap-3">
          {step === 'prompt' ? (
            <>
              <div className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto pr-1">
                <div className="grid gap-3 md:grid-cols-2">
                  <Field label="Prompt name">
                    <Input value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} placeholder="FCF Quality Screen" />
                  </Field>
                  <Field label="Thesis in a sentence">
                    <Input value={draft.thesis} onChange={(e) => setDraft({ ...draft, thesis: e.target.value })} />
                  </Field>
                </div>
                <div className="grid gap-3 md:grid-cols-4">
                  <Field label="Region">
                    <NativeSelect value={draft.region ?? ''} onChange={(e) => setDraft({ ...draft, region: e.target.value || null })}>
                      <option value="">Several</option>
                      {o?.regions.map((r) => <option key={r}>{r}</option>)}
                    </NativeSelect>
                  </Field>
                  <Field label="Sector" hint="Research preference">
                    <NativeSelect value={draft.sector ?? ''} onChange={(e) => setDraft({ ...draft, sector: e.target.value || null })}>
                      <option value="">Several</option>
                      {o?.sectors.map((s) => <option key={s}>{s}</option>)}
                    </NativeSelect>
                  </Field>
                  <Field label="Update frequency">
                    <NativeSelect value={draft.frequency} onChange={(e) => setDraft({ ...draft, frequency: e.target.value })}>
                      {o?.frequencies.map((f) => <option key={f}>{f}</option>)}
                    </NativeSelect>
                  </Field>
                  <Field label="Weight (0–1)" hint="0 = not run">
                    <Input type="number" min={0} max={1} step={0.01} value={draft.weight} onChange={(e) => setDraft({ ...draft, weight: Math.max(0, Math.min(1, Number(e.target.value) || 0)) })} />
                  </Field>
                </div>
                <Field label={`Prompt text · ${draft.promptText.length.toLocaleString()} / 10,000`} hint={current && !current.statesFormat ? 'It does not spell out the output format (company_name, ticker, isin, mic, confidence_score, investment_horizon, return_prediction): the competition may fail it.' : undefined}>
                  <Textarea rows={12} value={draft.promptText} onChange={(e) => setDraft({ ...draft, promptText: e.target.value })} placeholder="Research hypothesis, candidate universe, verification rules and exact JSON output format." className="font-data text-xs" />
                </Field>
                {!dirty && current?.design ? (
                  <details className="border border-border p-3 text-sm text-md">
                    <summary className="cursor-pointer font-medium text-hi">Feasibility and constraint manifest</summary>
                    <p className="mt-2">{current.design.feasibility}</p>
                    <pre className="mt-2 max-h-56 overflow-auto whitespace-pre-wrap text-xs">{JSON.stringify(current.design.constraints, null, 2)}</pre>
                  </details>
                ) : null}
              </div>
              <StepNav onNext={current ? () => setStep('run') : undefined} nextDisabled={!current || dirty} hint={dirty ? 'Save the changes, then run it' : undefined}>
                {current ? (
                  <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => act('delete', async () => { await api.spcDelete(current.prompt.id); pick(null); }, 'Deleted')} aria-label="Delete this prompt">
                    <Trash2 className="h-4 w-4" aria-hidden="true" />
                  </Button>
                ) : null}
                <Button size="sm" variant={current ? 'outline' : 'accent'} loading={busy === 'save'} disabled={busy !== null || !draft.promptText.trim() || !draft.name.trim() || (!!current && !dirty)} onClick={() => act('save', () => api.spcSave({ ...draft, id: current?.prompt.id ?? null }), current ? 'Saved' : 'Kept')}>
                  <Save className="h-4 w-4" aria-hidden="true" /> {current ? 'Save changes' : 'Keep this prompt'}
                </Button>
              </StepNav>
            </>
          ) : null}

          {step === 'run' && current ? (
            <>
              <div className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto pr-1">
                <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                  {ai ? <>
                  <Field label="Execution provider" className="w-48 max-w-full">
                    <NativeSelect value={runProvider} disabled={busy !== null} onChange={(e) => { setRunProvider(e.target.value); setRunModel(''); }}>
                      <option value="">{searching && !executionModels.some((choice) => choice.isDefault && choice.canSearch) ? 'Choose a web provider' : 'AI Engineer default'}</option>
                      {providers.map((provider) => <option key={provider}>{provider}</option>)}
                    </NativeSelect>
                  </Field>
                  {runProvider ? <Field label="Execution model" className="w-64 max-w-full">
                    <NativeSelect value={runModel} disabled={busy !== null} onChange={(e) => setRunModel(e.target.value)}>
                      <option value="">Choose a model</option>
                      {providerModels.map((choice) => <option key={choice.model} value={choice.model}>{choice.model}{choice.canSearch ? ' · web' : ''}</option>)}
                    </NativeSelect>
                  </Field> : execution ? <span className="text-xs text-md">{execution.provider} · {execution.model}</span> : null}
                  <Button variant="accent" loading={busy === 'run'} disabled={busy !== null || dirty || (!!runProvider && !execution) || (searching && !canSearch)}
                    onClick={() => act('run', () => api.spcRun(current.prompt.id, searching, execution ? [execution.provider, execution.model] : undefined))}>
                    <Play className="h-4 w-4" aria-hidden="true" /> Run prompt
                  </Button>
                  <span title="The provider may charge for web searches.">
                    <Checkbox label="Search the web, like the competition" checked={searching} disabled={busy !== null} onChange={(e) => {
                      const search = e.target.checked;
                      setSearch(search);
                      if (search && !execution?.canSearch) { setRunProvider(''); setRunModel(''); }
                    }} />
                  </span></> : null}
                  <span className="text-[11px] text-lo">{current.prompt.runAt ? `last run ${new Date(current.prompt.runAt).toLocaleString()} · ${current.prompt.model ?? '?'} ${current.prompt.modelVersion ?? ''}` : 'Not run yet.'}</span>
                </div>
                {dirty ? <p className="text-xs text-gold-ink">Save the current draft before testing it.</p> : null}
                {onReadiness ? <Button size="sm" variant="outline" className="justify-self-start" disabled={dirty || busy !== null}
                  onClick={() => onReadiness(current.prompt.id)}>Open readiness review</Button> : null}
                {!ai ? <Callout tone="accent" title="Run inside Pitwall">
                  Add an Anthropic API key in Settings → AI &amp; crew and enable provider-backed research. Return here, select Anthropic and a Claude model, then enable web search and run the prompt.
                </Callout> : null}
                {o && !canSearch && ai ? <p className="text-xs text-gold-ink">Choose a web-enabled model, connect a compatible provider in Settings → AI &amp; crew, or paste a sample generated externally.</p> : null}
                {current.lastRun ? <p className="text-xs text-md">{current.lastRun.searched ? `Provider reported ${current.lastRun.searches} web searches.` : 'Model run without requested web search.'}</p> : null}
                {history.length ? <details className="border border-border p-2">
                  <summary className="cursor-pointer text-sm text-hi">Sample history ({history.length})</summary>
                  <ul className="mt-2 grid gap-1 text-xs text-md">
                    {history.map((run) => <li className="border-t border-border pt-1" key={run.id}>
                      {new Date(run.createdAt).toLocaleString()} · {run.provider ?? 'Pasted sample'} · {run.modelVersion ?? 'Model unspecified'} · {run.searched == null ? 'Search unknown' : run.searched ? `${run.searches ?? 0} reported searches` : 'Web search off'} · {run.problems.length ? `${run.problems.length} validation issues` : 'Passed'}{run.currentPrompt ? '' : ' · Earlier prompt revision'}
                    </li>)}
                  </ul>
                </details> : null}
                {check ? (
                  <div className="grid gap-2">
                    {check.problems.length ? (
                      <Callout tone="danger" title="Sample failed local validation">
                        <ul className="grid max-h-40 gap-0.5 overflow-y-auto text-xs">{check.problems.map((p) => <li key={p}>{p}</li>)}</ul>
                      </Callout>
                    ) : (
                      <Callout tone="success" title={`${check.positions.length} positions pass local validation`}>
                        <span className="text-xs">
                          Regions: {Object.entries(check.regions).map(([r, n]) => `${r} ${n}`).join(' · ')} · counts for {current.segments.join(', ') || 'no segment yet'} · {Math.round(current.overlap * 100)}% of its names are in your other prompts.
                          {rows.some((row) => !row.sector) ? ` ${rows.filter((row) => !row.sector).length} missing sector classifications.` : ''}
                          {current.suggestedWeight != null ? ` Suggested weight ${current.suggestedWeight.toFixed(2)}, update ${current.suggestedFrequency ?? current.prompt.frequency}.` : ''}
                        </span>
                      </Callout>
                    )}
                    {!check.positions.length ? <Button size="sm" variant="outline" disabled={busy !== null} onClick={() =>
                      act('design', () => api.spcDesign('', current.prompt.region, current.prompt.sector), 'Different draft created').then(() => setStep('prompt'))
                    }>Try a different validation-first idea</Button> : null}
                    {check.warnings.map((w) => <p key={w} className="text-xs text-gold-ink">{w}</p>)}
                    {rows.length && !check.problems.length ? (
                      <div className="flex flex-wrap items-center gap-2">
                        <Button size="sm" variant="outline" loading={busy === 'verify'} disabled={busy !== null} onClick={() => act('verify', () => api.spcVerify(current.prompt.id), (v) => {
                          const n = v.instruments.filter((i) => i.listing === 'notFound').length;
                          const mismatched = v.instruments.filter((i) => i.listing === 'otherExchange' || i.listing === 'tickerMismatch').length;
                          const unchecked = v.instruments.filter((i) => i.listing == null || i.listing === 'unchecked').length;
                          return n || mismatched || unchecked ? `${n} not found · ${mismatched} ticker or exchange mismatches · ${unchecked} unverified` : 'All ISINs, venues and tickers matched';
                        })} title="Looks up each ISIN and MIC with OpenFIGI (a free public service) to see that the security exists and trades on that exchange">
                          <SearchCheck className="h-4 w-4" aria-hidden="true" /> {checkedListings ? 'Check listings again' : 'Check listings'}
                        </Button>
                        {notFound ? (
                          <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => act('drop', () => api.spcDropUnlisted(current.prompt.id), `Dropped ${notFound} not found`)} title="Removes the positions OpenFIGI has no record of, then checks the output again">
                            <XCircle className="h-4 w-4" aria-hidden="true" /> Drop {notFound} not found
                          </Button>
                        ) : null}
                        <details className="text-[11px] text-lo">
                          <summary className="cursor-pointer">OpenFIGI key {o?.openfigiKey ? '(saved)' : '(optional, faster)'}</summary>
                          <div className="mt-1 flex items-center gap-1">
                            <Input type="password" value={figiKey} onChange={(e) => setFigiKey(e.target.value)} placeholder="Free key from openfigi.com" aria-label="OpenFIGI key" className="h-7 w-48 text-xs" autoComplete="off" />
                            <Button size="sm" variant="ghost" disabled={!figiKey.trim() || busy !== null} onClick={() => act('figi', async () => { await api.spcSetOpenfigiKey(figiKey.trim()); setFigiKey(''); }, 'Key kept in the keychain')}>Save</Button>
                            {o?.openfigiKey ? <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => act('figi', () => api.spcSetOpenfigiKey(null), 'Key forgotten')}>Forget</Button> : null}
                          </div>
                        </details>
                      </div>
                    ) : null}
                    {rows.length ? (
                      <div className="max-h-56 overflow-y-auto border border-border">
                        <table className="w-full table-fixed border-collapse text-xs">
                          <thead className="sticky top-0 bg-s2 text-left text-[10px] uppercase tracking-widest text-lo">
                            <tr><th className="w-[28%] px-2 py-1">Company</th><th className="px-2 py-1">ISIN · MIC</th><th className="w-[18%] px-2 py-1">Sector</th><th className="w-14 px-2 py-1 text-right">Conf.</th><th className="w-12 px-2 py-1 text-right">Days</th><th className="w-14 px-2 py-1 text-right">Return</th><th className="w-7 px-1 py-1" aria-label="Listing" /></tr>
                          </thead>
                          <tbody>
                            {rows.map((p) => (
                              <tr key={p.isin} className="border-t border-border">
                                <td className="truncate px-2 py-1 text-hi" title={p.company}>{p.company} <span className="text-lo">{p.ticker}</span></td>
                                <td className="truncate px-2 py-1 font-data" title={p.listingDetail ?? undefined}>{p.isin} · {p.mic}</td>
                                <td className="px-2 py-1 text-md">
                                  <NativeSelect aria-label={`GICS sector for ${p.ticker}`} value={p.sector ?? ''} disabled={busy !== null} className="min-h-7 w-full py-0 text-xs" onChange={(event) => void act('sector', () => api.spcSetSector(current.prompt.id, p.isin, event.target.value))}>
                                    <option value="" disabled>Unknown</option>
                                    {o?.sectors.map((s) => <option key={s}>{s}</option>)}
                                  </NativeSelect>
                                </td>
                                <td className={cn('px-2 py-1 text-right font-data', p.confidence < 0 ? 'text-danger-ink' : 'text-success-ink')}>{p.confidence.toFixed(2)}</td>
                                <td className="px-2 py-1 text-right font-data">{p.horizon}</td>
                                <td className="px-2 py-1 text-right font-data">{(p.ret * 100).toFixed(1)}%</td>
                                <td className="px-1 py-1"><Listing i={p} /></td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    ) : null}
                  </div>
                ) : null}
                <div className="grid gap-2 border-t border-border pt-3">
                  <p className="text-sm text-md">Copy the prompt into a web-enabled chat, run it, then paste the exact JSON response below.</p>
                  <div className="flex flex-wrap gap-1.5">
                    {CHAT_SERVICES.map((service) => <Button key={service.id} size="sm" variant="outline" disabled={dirty || !current.prompt.promptText.trim()} onClick={() => openChat(service, current.prompt.promptText)}>Copy &amp; open {service.label}</Button>)}
                    <Button size="sm" variant="ghost" disabled={dirty || !current.prompt.promptText.trim()} onClick={() => copy('Prompt', current.prompt.promptText)}>Copy for another chat</Button>
                  </div>
                  <Textarea rows={4} value={pasted} onChange={(e) => setPasted(e.target.value)} placeholder='[{"company_name": …}]' className="font-data text-xs" aria-label="Output to check" />
                  <div className="flex flex-wrap items-end gap-2">
                    <Field label="Model" className="w-36">
                      <NativeSelect value={model} onChange={(e) => setModel(e.target.value)}>
                        <option value="">{current.prompt.model ?? 'as before'}</option>
                        {o?.models.map((m) => <option key={m}>{m}</option>)}
                      </NativeSelect>
                    </Field>
                    <Field label="Exact execution model" className="min-w-52">
                      <Input list={modelList} value={version} onChange={(e) => setVersion(e.target.value)} maxLength={100} />
                    </Field>
                    <datalist id={modelList}>
                      {modelOptions.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
                    </datalist>
                    <Button size="sm" variant="outline" loading={busy === 'check'} disabled={dirty || !pasted.trim() || busy !== null} onClick={() => act('check', () => api.spcCheck(current.prompt.id, pasted, model || null, version || null))}>
                      <CheckCircle2 className="h-4 w-4" aria-hidden="true" /> Check this output
                    </Button>
                  </div>
                </div>
              </div>
              <StepNav onBack={() => setStep('prompt')} onNext={() => setStep('submit')} nextDisabled={!check?.positions.length || check.problems.length > 0} hint={check?.problems.length ? 'Fix the prompt or run it again' : undefined} />
            </>
          ) : null}

          {step === 'submit' && current && check ? (
            <>
              <div className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto pr-1">
                <p className="text-sm text-md">Review the prompt, exact sample, model, frequency, and weight before sending. BRAIN evaluates the entry after it receives it.</p>
                {current.prompt.status === 'tested' && !rawSampleAccepted ? <Callout tone="gold" title="The sample needs a plain JSON array">Paste the model’s exact array in Run & check, with the seven required fields and numeric values. Markdown fences, wrappers, and extra fields are outside BRAIN’s submission format.</Callout> : null}
                {current.prompt.status === 'tested' && !modelAccepted ? <Callout tone="gold" title={formError ? 'BRAIN submission form unavailable' : !form ? 'Checking BRAIN’s submission form' : 'A supported model is required'}>
                  {formError ? <div className="flex flex-wrap items-center gap-2">{formError}<Button size="sm" variant="outline" onClick={() => setFormAttempt((n) => n + 1)}>Retry BRAIN form</Button></div> : form ? 'Use a supported model to produce the sample, then select its exact version in Run & check.' : 'Pitwall is loading the current model choices.'}
                </Callout> : null}
                <div className="border border-border px-3">
                  <CopyRow label="Prompt name" value={current.prompt.name} />
                  <CopyRow label="Prompt text" value={current.prompt.promptText} mono />
                  <CopyRow label="Model" value={current.prompt.model ?? ''} />
                  <CopyRow label="Model version" value={current.prompt.modelVersion ?? ''} mono />
                  <CopyRow label="Update frequency" value={current.prompt.frequency} />
                  <CopyRow label="Weight" value={current.prompt.weight.toFixed(2)} mono />
                  <CopyRow label="Sample output" value={current.prompt.outputJson ?? check.json} mono />
                </div>
                {tooFew ? <Callout tone="gold" title="At least three positions for generated prompts">
                  This sample is useful for testing. Expand the verified sample before live submission.
                </Callout> : null}
                {notFound || wrongListings ? <Callout tone="danger" title="Correct the sample's listing evidence">
                  {notFound} not found · {wrongListings} ticker or exchange mismatches. Return to Run &amp; check to correct them.
                </Callout> : null}
                {c?.short.length ? <p className="text-[11px] text-gold-ink">Account-wide coverage still needed · {c.short.join(' · ')}.</p> : null}
              </div>
              <StepNav onBack={() => setStep('run')}>
                {current.prompt.status === 'tested' ? <>
                  <label className="flex items-center gap-2 text-xs">
                    <input type="checkbox" checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} />
                    I confirm this BRAIN prompt submission
                  </label>
                  <Button size="sm" variant="accent" loading={busy === 'submit'} disabled={!confirmed || !modelAccepted || !rawSampleAccepted || tooFew || Boolean(notFound || wrongListings) || dirty || busy !== null}
                    onClick={() => { setConfirmed(false); void act('submit', async () => { await api.spcSubmitLive(current.prompt.id, true); load(); }, 'Submitted to BRAIN'); }}>
                    Submit prompt
                  </Button>
                </> : null}
              </StepNav>
            </>
          ) : null}
        </div>
      </Stepper>
    </div>
  );
}
