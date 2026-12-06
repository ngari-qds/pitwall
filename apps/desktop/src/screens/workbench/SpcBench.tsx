import { useCallback, useEffect, useMemo, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect, SectionHeading, StepNav, Stepper, Textarea, cn } from '@pitwall/ui';
import { AlertTriangle, CheckCircle2, ClipboardCopy, Play, Plus, Save, SearchCheck, Sparkles, Trash2, XCircle } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type SpcInstrument, type SpcOverview, type SpcPromptDraft, type SpcView } from '../../ipc';

type Step = 'prompt' | 'run' | 'submit';

const STATUS: Record<string, { label: string; variant: 'neutral' | 'accent' | 'success' }> = {
  draft: { label: 'draft', variant: 'neutral' },
  tested: { label: 'tested', variant: 'accent' },
  submitted: { label: 'submitted', variant: 'success' },
};

const EMPTY: SpcPromptDraft = { id: null, name: '', thesis: '', promptText: '', region: null, sector: null, frequency: 'Weekly', weight: 0.5 };

/** How a listing check reads, in a word and an icon. */
function Listing({ i }: { i: SpcInstrument }) {
  const [Icon, tone, word, fallback] =
    i.listing === 'listed'
      ? [CheckCircle2, 'text-success-ink', 'Listed', 'Listed on the exchange named']
      : i.listing === 'otherExchange'
        ? [AlertTriangle, 'text-gold-ink', 'On another exchange', 'Listed, but not on the exchange named']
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

/**
 * SPC prompts: a written thesis an LLM turns into a long/short portfolio of global equities, run
 * daily by the competition. Your AI Engineer writes each new one unlike every prompt you have (other
 * mechanisms, other companies, segments not yet covered), runs it the way the competition does, and
 * the output is checked as the competition validates it. Everything to submit is laid out to copy;
 * Pitwall never submits for you.
 */
export function SpcBench() {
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
  const [search, setSearch] = useState(true);
  const [figiKey, setFigiKey] = useState('');

  const load = useCallback(() => {
    api.spcOverview().then(setO).catch((e) => toast.error(errorMessage(e)));
  }, []);
  useEffect(load, [load]);

  const current: SpcView | null = useMemo(() => o?.prompts.find((p) => p.prompt.id === selected) ?? null, [o, selected]);
  const pick = (v: SpcView | null) => {
    setSelected(v?.prompt.id ?? null);
    setDraft(v ? { id: v.prompt.id, name: v.prompt.name, thesis: v.prompt.thesis, promptText: v.prompt.promptText, region: v.prompt.region, sector: v.prompt.sector, frequency: v.prompt.frequency, weight: v.prompt.weight } : EMPTY);
    setPasted('');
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

  const ai = !!o && !o.crew.startsWith('rules');
  const c = o?.coverage;
  const dirty = !!current && (draft.name !== current.prompt.name || draft.thesis !== current.prompt.thesis || draft.promptText !== current.prompt.promptText || draft.region !== current.prompt.region || draft.sector !== current.prompt.sector || draft.frequency !== current.prompt.frequency || draft.weight !== current.prompt.weight);
  const check = current?.check;
  const rows: SpcInstrument[] = current?.instruments.length
    ? current.instruments
    : (check?.positions ?? []).map((p) => ({ isin: p.isin, ticker: p.ticker, mic: p.mic, company: p.company_name, confidence: p.confidence_score, horizon: p.investment_horizon, ret: p.return_prediction, sector: check?.sectors[p.isin] ?? null, listing: null, listingDetail: null }));
  const notFound = rows.filter((r) => r.listing === 'notFound').length;
  const checkedListings = rows.some((r) => r.listing);
  const searching = search && !!o?.canSearch;
  const steps = [
    { id: 'prompt', title: 'Prompt', summary: current ? `${current.chars.toLocaleString()} / 10,000 characters` : 'write or generate one', done: !!current },
    { id: 'run', title: 'Run & check', summary: check ? (check.problems.length ? `${check.problems.length} problem(s)` : `${check.positions.length} positions pass`) : 'not run yet', disabled: !current, done: !!check && !check.problems.length },
    { id: 'submit', title: 'Submit', summary: current?.prompt.status === 'submitted' ? 'marked submitted' : 'copy each field', disabled: !current || !check || check.problems.length > 0, done: current?.prompt.status === 'submitted' },
  ];

  return (
    <div className="grid h-full min-h-0 gap-4 xl:grid-cols-[20rem_minmax(0,1fr)]">
      <Card className="flex min-h-0 flex-col gap-3 p-4">
        <div className="flex shrink-0 items-start justify-between gap-2">
          <SectionHeading as="h3" title="SPC prompts" eyebrow="Never repeated" className="[&_h3]:text-xl [&_.ah-accent-rule]:mb-3" />
          <Button size="sm" variant="outline" onClick={() => { pick(null); setStep('prompt'); }} title="Write one yourself">
            <Plus className="h-3.5 w-3.5" aria-hidden="true" /> New
          </Button>
        </div>
        {c ? (
          <div className="grid shrink-0 grid-cols-2 gap-x-3 gap-y-1 text-[11px] text-md">
            <span title="Different instruments across your prompts' passing outputs; the competition asks for 500">Instruments <b className={c.instruments >= 500 ? 'text-success-ink' : 'text-hi'}>{c.instruments}</b>/500</span>
            <span title="Of 14: 3 regions and 11 sectors; a prompt counts for one when 10% of its names are in it">Segments <b className={c.segments.length >= 5 ? 'text-success-ink' : 'text-hi'}>{c.segments.length}</b>/5</span>
            <span title="The most prompts any one instrument is in; at most 20">Most shared <b className="text-hi">{c.mostShared?.[1] ?? 0}</b>/20</span>
            <span title="Prompts kept in the last 24 hours; the competition takes 50 a day">Today <b className="text-hi">{c.today}</b>/50</span>
          </div>
        ) : null}
        <div className="grid shrink-0 gap-2 border-t border-border pt-3">
          <Input value={guidance} onChange={(e) => setGuidance(e.target.value)} placeholder="An idea or area (optional)" aria-label="Guidance for the Engineer" />
          <div className="grid grid-cols-2 gap-2">
            <NativeSelect aria-label="Region" value={region} onChange={(e) => setRegion(e.target.value)} className="text-xs">
              <option value="">Any region</option>
              {o?.regions.map((r) => <option key={r}>{r}</option>)}
            </NativeSelect>
            <NativeSelect aria-label="Sector" value={sector} onChange={(e) => setSector(e.target.value)} className="text-xs">
              <option value="">Any sector</option>
              {o?.sectors.map((s) => <option key={s}>{s}</option>)}
            </NativeSelect>
          </div>
          <Button size="sm" variant="accent" loading={busy === 'generate'} disabled={!ai || busy !== null} onClick={() => act('generate', () => api.spcGenerate(guidance, region || null, sector || null), (v) => (v.reviewed?.length ? `A new prompt, unlike the ones you have; the reviewer changed ${v.reviewed.length} thing${v.reviewed.length === 1 ? '' : 's'}: ${v.reviewed.slice(0, 3).join('; ')}` : v.reviewed ? 'A new prompt, unlike the ones you have; the reviewer found nothing to fix' : 'A new prompt, unlike the ones you have')).then(() => setStep('prompt'))} title={ai ? 'The AI Engineer writes a prompt unlike every one you have, aimed at segments not yet covered' : 'Connect an AI provider in Settings → AI & crew'}>
            <Sparkles className="h-4 w-4" aria-hidden="true" /> Write a new one with AI
          </Button>
          {!ai && o ? <p className="text-[11px] text-gold-ink">No AI provider is connected (Settings → AI & crew): write prompts yourself and paste outputs to check.</p> : null}
        </div>
        <ul className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)] content-start gap-1.5 overflow-y-auto pr-1">
          {o && !o.prompts.length ? <li className="text-xs text-md">No prompts yet. Write one with AI, or with New.</li> : null}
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
                  <Field label="Sector" hint="Counts as its segment">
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
                  <Textarea rows={12} value={draft.promptText} onChange={(e) => setDraft({ ...draft, promptText: e.target.value })} placeholder="Your thesis, the universe to search, how to rank, about 50 equities, horizons tied to catalysts, and the exact JSON output format." className="font-data text-xs" />
                </Field>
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
                  <Button variant="accent" loading={busy === 'run'} disabled={!ai || busy !== null} onClick={() => act('run', () => api.spcRun(current.prompt.id, searching), (v) => `${v.lastRun?.searched ? `Run with ${v.lastRun.searches} web search${v.lastRun.searches === 1 ? '' : 'es'} and checked` : 'Run and checked'}${v.stability != null ? ` · ${Math.round(v.stability * 100)}% of the names match the last run` : ''}`)} title={ai ? 'The AI Engineer runs the prompt as the competition does and the output is checked' : 'Connect an AI provider in Settings → AI & crew'}>
                    <Play className="h-4 w-4" aria-hidden="true" /> Run with the AI Engineer
                  </Button>
                  <span title={o?.canSearch ? 'The competition runs prompts with web search on, so the Engineer looks up today’s news, prices and listings as it would. Each search is billed by the provider (Claude: about $10 per 1,000).' : 'Web search needs the Engineer on Claude (API key) or on OpenRouter; other providers run without it.'}>
                    <Checkbox label="Search the web, like the competition" checked={searching} disabled={!o?.canSearch || busy !== null} onChange={(e) => setSearch(e.target.checked)} />
                  </span>
                  <span className="text-[11px] text-lo">{current.prompt.runAt ? `last run ${new Date(current.prompt.runAt).toLocaleString()} · ${current.prompt.model ?? '?'} ${current.prompt.modelVersion ?? ''}` : 'Not run yet.'}</span>
                </div>
                {o && !o.canSearch && ai ? <p className="text-[11px] text-gold-ink">This Engineer cannot search the web, so the run uses what the model already knows. Put the Engineer on Claude or OpenRouter (Settings → AI & crew) to search like the competition.</p> : null}
                {check ? (
                  <div className="grid gap-2">
                    {check.problems.length ? (
                      <Callout tone="danger" title={`${check.problems.length} problem(s): the competition would fail it`}>
                        <ul className="grid max-h-40 gap-0.5 overflow-y-auto text-xs">{check.problems.map((p) => <li key={p}>{p}</li>)}</ul>
                      </Callout>
                    ) : (
                      <Callout tone="success" title={`${check.positions.length} positions pass every check`}>
                        <span className="text-xs">
                          Regions: {Object.entries(check.regions).map(([r, n]) => `${r} ${n}`).join(' · ')} · counts for {current.segments.join(', ') || 'no segment yet'} · {Math.round(current.overlap * 100)}% of its names are in your other prompts.
                          {current.suggestedWeight != null ? ` Suggested weight ${current.suggestedWeight.toFixed(2)}, update ${current.suggestedFrequency ?? current.prompt.frequency}.` : ''}
                        </span>
                      </Callout>
                    )}
                    {check.warnings.map((w) => <p key={w} className="text-xs text-gold-ink">{w}</p>)}
                    {rows.length && !check.problems.length ? (
                      <div className="flex flex-wrap items-center gap-2">
                        <Button size="sm" variant="outline" loading={busy === 'verify'} disabled={busy !== null} onClick={() => act('verify', () => api.spcVerify(current.prompt.id), (v) => {
                          const n = v.instruments.filter((i) => i.listing === 'notFound').length;
                          const moved = v.instruments.filter((i) => i.listing === 'otherExchange').length;
                          return n || moved ? `${n} not found, ${moved} on another exchange` : 'Every ISIN is listed where the output says';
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
                                <td className="truncate px-2 py-1 text-md" title={p.sector ?? 'No sector given'}>{p.sector ?? '—'}</td>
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
                  <p className="text-xs text-md">Or paste an output you got elsewhere (the competition&apos;s own test, another app) to check and keep it:</p>
                  <Textarea rows={4} value={pasted} onChange={(e) => setPasted(e.target.value)} placeholder='[{"company_name": …}]' className="font-data text-xs" aria-label="Output to check" />
                  <div className="flex flex-wrap items-end gap-2">
                    <Field label="Model" className="w-36">
                      <NativeSelect value={model} onChange={(e) => setModel(e.target.value)}>
                        <option value="">{current.prompt.model ?? 'as before'}</option>
                        {o?.models.map((m) => <option key={m}>{m}</option>)}
                      </NativeSelect>
                    </Field>
                    <Field label="Model version" className="w-48">
                      <Input value={version} onChange={(e) => setVersion(e.target.value)} placeholder={current.prompt.modelVersion ?? 'opus4.8, gpt5.4'} maxLength={100} />
                    </Field>
                    <Button size="sm" variant="outline" loading={busy === 'check'} disabled={!pasted.trim() || busy !== null} onClick={() => act('check', () => api.spcCheck(current.prompt.id, pasted, model || null, version || null), 'Checked')}>
                      <CheckCircle2 className="h-4 w-4" aria-hidden="true" /> Check this output
                    </Button>
                  </div>
                </div>
              </div>
              <StepNav onBack={() => setStep('prompt')} onNext={() => setStep('submit')} nextDisabled={!check || check.problems.length > 0} hint={check?.problems.length ? 'Fix the prompt or run it again' : undefined} />
            </>
          ) : null}

          {step === 'submit' && current && check ? (
            <>
              <div className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto pr-1">
                <p className="text-xs text-md">Copy each field into the competition&apos;s form. Pitwall never submits for you. Weight and update frequency follow the output&apos;s check; change them on the Prompt step if you like.</p>
                <div className="border border-border px-3">
                  <CopyRow label="Prompt name" value={current.prompt.name} />
                  <CopyRow label="Prompt text" value={current.prompt.promptText} mono />
                  <CopyRow label="Model" value={current.prompt.model ?? ''} />
                  <CopyRow label="Model version" value={current.prompt.modelVersion ?? ''} mono />
                  <CopyRow label="Update frequency" value={current.prompt.frequency} />
                  <CopyRow label="Weight" value={current.prompt.weight.toFixed(2)} mono />
                  <CopyRow label="Sample output" value={check.json} mono />
                </div>
                {c?.short.length ? <p className="text-[11px] text-gold-ink">Across your prompts, still short of the rules: {c.short.join(' · ')}.</p> : null}
              </div>
              <StepNav onBack={() => setStep('run')}>
                <Button size="sm" variant={current.prompt.status === 'submitted' ? 'ghost' : 'accent'} loading={busy === 'mark'} disabled={busy !== null} onClick={() => act('mark', () => api.spcMark(current.prompt.id, current.prompt.status !== 'submitted'), current.prompt.status === 'submitted' ? 'Marked as not submitted' : 'Marked as submitted')}>
                  <CheckCircle2 className="h-4 w-4" aria-hidden="true" /> {current.prompt.status === 'submitted' ? 'Not submitted after all' : 'I submitted it'}
                </Button>
              </StepNav>
            </>
          ) : null}
        </div>
      </Stepper>
    </div>
  );
}
