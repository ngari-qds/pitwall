import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Callout, Card, Field, Input, NativeSelect, Panel, Tabs, Textarea, ToggleRow, cn } from '@pitwall/ui';
import { FlaskConical, KeyRound, Plus, RotateCcw, Trash2 } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type AiCallRow, type AiOverview, type AiSettings, type Charter, type ModelInfo, type ModelProbe, type PrivacyMode, type ProviderView } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { fmtTime } from './shared';
import { modelCaveat } from '../../lib/modelFit';

const PRIVACY: { value: PrivacyMode; label: string; body: string }[] = [
  { value: 'off', label: 'Off', body: 'No AI. Nothing is sent anywhere; the rule crew does every job.' },
  { value: 'localOnly', label: 'This computer only', body: 'Only a model running on this computer (Ollama, LM Studio). Nothing leaves the machine.' },
  { value: 'providerMetadata', label: 'AI provider: no expressions', body: 'Your words, catalog descriptions and aggregate statistics go to the AI providers you set up. Never alpha expressions: the Scrutineer and Analyst use their rules.' },
  { value: 'providerFull', label: 'AI provider: with expressions', body: 'The above plus candidate expressions and summary statistics, so every crew role can work. Never credentials, session tokens or raw daily PnL.' },
];

type CrewTab = 'providers' | 'roles' | 'charters' | 'privacy' | 'log';

/** Where AI requests go, said plainly: there is no Pitwall server. */
function WhereDataGoes({ ai, privacy }: { ai: AiOverview; privacy: PrivacyMode }) {
  const remote = ai.providers.filter((p) => p.config.enabled && !p.local && (p.keyStored || !p.needsKey)).map((p) => p.label);
  const local = privacy === 'localOnly' || remote.length === 0;
  return (
    <Callout tone={privacy === 'off' || local ? 'success' : 'accent'} title="Where your data goes">
      Pitwall has no server and uploads nothing to its makers or anyone else. Your BRAIN data stays in this computer's database and only ever travels between this computer and BRAIN.{' '}
      {privacy === 'off'
        ? 'With AI off, nothing is sent to any AI service.'
        : local
          ? 'With a local model, AI requests go to the runtime on this computer and never leave it.'
          : `When an AI feature runs, its request goes over HTTPS straight from this computer to the provider that role uses (${remote.join(', ')}), under your own key and that provider’s terms, carrying only what the privacy mode allows.`}{' '}
      Every request is in the transmission log.
    </Callout>
  );
}

/** The Pit Crew: providers and keys, role routing, charters, privacy and the transmission log. */
export function CrewPanel() {
  const [ai, setAi] = useState<AiOverview | null>(null);
  const [draft, setDraft] = useState<AiSettings | null>(null);
  const [tab, setTab] = useState<CrewTab>('providers');
  const [log, setLog] = useState<AiCallRow[]>([]);
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    api
      .aiOverview()
      .then((o) => {
        setAi(o);
        setDraft((d) => d ?? o.settings);
      })
      .catch((e) => toast.error(errorMessage(e)));
    api.aiLog(50).then(setLog).catch(() => undefined);
  }, []);
  useEffect(load, [load]);

  async function run(p: Promise<AiOverview>, ok: string) {
    setBusy(true);
    try {
      const o = await p;
      setAi(o);
      setDraft(o.settings);
      toast.success(ok);
      // Everything that says who drafts (Invent, plans, the autopilot) reads the crew again.
      window.dispatchEvent(new Event('pw:ai-changed'));
      return true;
    } catch (e) {
      toast.error(errorMessage(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  if (!ai || !draft) return null;
  const usingAi = !ai.crew.startsWith('rules');
  const save = (next: AiSettings, ok: string) => run(api.aiSave(next), ok);
  return (
    <div className="grid gap-5">
      <Card className="flex flex-wrap items-center justify-between gap-3 p-4">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <Badge variant={usingAi ? 'success' : 'neutral'}>{usingAi ? 'AI crew' : 'rule crew'}</Badge>
          <span className="truncate text-sm text-md" title={ai.crew}>{ai.crew}</span>
        </div>
        <span className="text-xs text-lo">{fmtInt(ai.tokens24h)} of {fmtInt(ai.settings.dailyTokens)} AI tokens in the last 24 h</span>
      </Card>
      <Tabs<CrewTab>
        label="AI & crew"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'providers', label: 'Providers', badge: <Badge variant="neutral">{ai.providers.filter((p) => p.config.enabled && (p.keyStored || !p.needsKey)).length}</Badge> },
          { value: 'roles', label: 'Roles & routing' },
          { value: 'charters', label: 'Charters' },
          { value: 'privacy', label: 'Privacy & limits' },
          { value: 'log', label: 'Transmission log' },
        ]}
      />
      {tab === 'providers' ? <Providers ai={ai} draft={draft} busy={busy} run={run} save={save} /> : null}
      {tab === 'roles' ? <Roles ai={ai} draft={draft} busy={busy} run={run} save={save} /> : null}
      {tab === 'charters' ? <Charters ai={ai} busy={busy} run={run} /> : null}
      {tab === 'privacy' ? (
        <Card className="grid gap-5 p-6 lg:grid-cols-2">
          <fieldset className="grid gap-2">
            <legend className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Privacy mode</legend>
            {PRIVACY.map((p) => (
              <label key={p.value} className={`flex cursor-pointer gap-3 border p-3 ${draft.privacy === p.value ? 'border-accent' : 'border-border'}`}>
                <input type="radio" name="privacy" className="mt-1" checked={draft.privacy === p.value} onChange={() => setDraft({ ...draft, privacy: p.value })} />
                <span>
                  <span className="text-sm text-hi">{p.label}</span>
                  <span className="block text-xs text-md">{p.body}</span>
                </span>
              </label>
            ))}
          </fieldset>
          <div className="grid content-start gap-4">
            <WhereDataGoes ai={ai} privacy={draft.privacy} />
            <Field label="Daily token cap" hint="All roles and providers together">
              <Input type="number" min={0} step={10000} value={draft.dailyTokens} onChange={(e) => setDraft({ ...draft, dailyTokens: Math.max(0, Number(e.target.value) || 0) })} />
            </Field>
            <ToggleRow label="Cross-review: a second model checks the first (Scrutineer and Team Principal use another provider)" checked={draft.crossReview} onChange={(e) => setDraft({ ...draft, crossReview: e.target.checked })} />
            <div>
              <Button variant="accent" loading={busy} onClick={() => save(draft, 'Saved; the crew follows from its next step')}>Save</Button>
            </div>
          </div>
        </Card>
      ) : null}
      {tab === 'log' ? (
        <Card className="p-6">
          {log.length === 0 ? <p className="text-sm text-lo">Nothing has been sent to an AI provider.</p> : null}
          <ol className="grid max-h-[60vh] gap-0 overflow-y-auto">
            {log.map((c) => (
              <li key={c.id} className="grid gap-1 border-t border-border/60 py-2 text-xs first:border-0">
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                  <span className="font-data text-lo">{fmtTime(c.ts)}</span>
                  <span className="text-hi">{c.feature}</span>
                  <span className="break-all font-data text-md">{c.provider}:{c.model}</span>
                  <span className="font-data text-md">in {fmtInt(c.inputTokens)} · out {fmtInt(c.outputTokens)} · cached {fmtInt(c.cacheReadTokens)}</span>
                  <span className="text-lo">{c.privacyMode}</span>
                </div>
                {c.payloadPreview ? <p className="truncate font-data text-lo" title={c.payloadPreview}>{c.payloadPreview}</p> : null}
              </li>
            ))}
          </ol>
        </Card>
      ) : null}
    </div>
  );
}

type Run = (p: Promise<AiOverview>, ok: string) => Promise<boolean>;

function Providers({ ai, draft, busy, run, save }: { ai: AiOverview; draft: AiSettings; busy: boolean; run: Run; save: (s: AiSettings, ok: string) => Promise<boolean> }) {
  const [preset, setPreset] = useState('openai');
  const [newId, setNewId] = useState('');
  const [url, setUrl] = useState('');
  const [newKey, setNewKey] = useState('');
  // The provider just added: its card opens and tests itself.
  const [fresh, setFresh] = useState<string | null>(null);
  const chosen = ai.presets.find((p) => p.id === preset);
  async function add() {
    const pid = (newId.trim() || preset).toLowerCase();
    const key = chosen?.needsKey ? newKey.trim() : '';
    const same = ai.providers.some((p) => p.config.id === pid && p.config.preset === preset);
    // A provider already set up the same way (the built-in Claude) needs only its key.
    const ok = same && !url.trim() ? true : await save({ ...draft, providers: [...draft.providers.filter((p) => p.id !== pid), { id: pid, preset, baseUrl: url.trim() || null, jsonSchema: null, local: null, enabled: true }] }, key ? `Set up ${pid}; storing its key…` : `Set up ${pid}`);
    if (!ok) return;
    if (key && !(await run(api.aiSetKey(pid, key), `${pid} is ready; testing it…`))) return;
    setNewId('');
    setUrl('');
    setNewKey('');
    setFresh(pid);
  }
  return (
    <div className="grid items-start gap-5 2xl:grid-cols-[minmax(0,1fr)_22rem]">
      <div className="grid min-w-0 gap-3">
        {ai.providers.map((p) => (
          <ProviderCard key={`${p.config.id}${fresh === p.config.id ? ':new' : ''}`} p={p} fresh={fresh === p.config.id} draft={draft} busy={busy} run={run} save={save} aggregator={!!ai.presets.find((x) => x.id === p.config.preset)?.aggregator} />
        ))}
        <p className="text-xs text-lo">Keys stay in the OS credential store and are never shown again; requests go straight from this computer to the provider a role uses.</p>
      </div>
      <Card className="order-first p-5 2xl:order-none">
        <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Add a provider</p>
        <div className="mt-3 grid gap-3">
          <Field label="Service" hint={chosen ? `${chosen.note}${chosen.aggregator ? ' Many vendors behind one key: give each role a different vendor\'s model below, and reviewers get a second opinion from another vendor.' : ''}` : undefined}>
            <NativeSelect value={preset} onChange={(e) => setPreset(e.target.value)}>
              <optgroup label="Many models, one key">
                {ai.presets.filter((x) => x.aggregator).map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}
              </optgroup>
              <optgroup label="One vendor">
                {ai.presets.filter((x) => !x.aggregator && !x.local && x.id !== 'custom').map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}
              </optgroup>
              <optgroup label="This computer, or any other">
                {ai.presets.filter((x) => !x.aggregator && (x.local || x.id === 'custom')).map((x) => <option key={x.id} value={x.id}>{x.label}</option>)}
              </optgroup>
            </NativeSelect>
          </Field>
          <Field label="Name" hint="Letters, digits, - and _ (default: the service)">
            <Input value={newId} onChange={(e) => setNewId(e.target.value)} placeholder={preset} />
          </Field>
          <Field label="Address" hint={chosen?.base ? `Default ${chosen.base}` : 'Required for a custom service'}>
            <Input value={url} onChange={(e) => setUrl(e.target.value)} placeholder={chosen?.base || 'https://…/v1/'} />
          </Field>
          {chosen?.needsKey ? (
            <Field label="API key" hint="Kept in the OS credential store; the provider is tested as soon as it is added">
              <Input type="password" autoComplete="off" value={newKey} onChange={(e) => setNewKey(e.target.value)} placeholder="Paste the API key" aria-label="API key for the new provider" />
            </Field>
          ) : null}
          <Button variant="accent" loading={busy} onClick={add}><Plus className="h-4 w-4" aria-hidden="true" /> {chosen?.needsKey && newKey.trim() ? 'Add and test' : 'Add'}</Button>
        </div>
      </Card>
    </div>
  );
}

function ProviderCard({ p, fresh, draft, busy, run, save, aggregator }: { p: ProviderView; fresh: boolean; draft: AiSettings; busy: boolean; run: Run; save: (s: AiSettings, ok: string) => Promise<boolean>; aggregator: boolean }) {
  const [key, setKey] = useState('');
  const [models, setModels] = useState<ModelInfo[] | null>(null);
  const [testModel, setTestModel] = useState('');
  const [probe, setProbe] = useState<ModelProbe | null>(null);
  const [testing, setTesting] = useState(false);
  // Open while it matters (just added, or tested), whatever the panel remembered.
  const [open, setOpen] = useState<boolean | undefined>(fresh ? true : undefined);
  const result = useRef<HTMLDivElement | null>(null);
  const id = p.config.id;
  async function test() {
    setTesting(true);
    setOpen(true);
    try {
      setProbe(await api.aiTest(id, testModel || null));
      requestAnimationFrame(() => result.current?.scrollIntoView({ block: 'nearest' }));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setTesting(false);
    }
  }
  const ready = p.config.enabled && (p.keyStored || !p.needsKey);
  // A provider just added tests itself once, so you see at once whether the key and a model work.
  const tested = useRef(false);
  useEffect(() => {
    if (fresh && ready && !tested.current) {
      tested.current = true;
      void test();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fresh, ready]);
  // The deep and fast models chosen for this provider (for the default one, the settings-wide
  // choice counts first, as the crew reads it).
  const deep = (p.default ? draft.deepModel : null) ?? p.config.deepModel ?? null;
  const fast = (p.default ? draft.fastModel : null) ?? p.config.fastModel ?? null;
  const listModels = () => {
    if (!models && ready) api.aiModels(id).then(setModels).catch(() => undefined);
  };
  const setModels2 = (change: { deepModel?: string | null; fastModel?: string | null }, ok: string) => {
    const mine = draft.providers.some((x) => x.id === id);
    const config = { ...p.config, ...change };
    const providers = mine ? draft.providers.map((x) => (x.id === id ? { ...x, ...change } : x)) : [...draft.providers, config];
    return save({ ...draft, ...(p.default ? change : {}), providers }, ok);
  };
  const setEnabled = (enabled: boolean) => {
    const mine = draft.providers.some((x) => x.id === id);
    const providers = mine ? draft.providers.map((x) => (x.id === id ? { ...x, enabled } : x)) : [...draft.providers, { ...p.config, enabled }];
    return save({ ...draft, providers }, enabled ? `${id} on` : `${id} off`);
  };
  return (
    <Panel
      id={`crew.provider.${id}`}
      defaultOpen={p.default && !p.keyStored && p.needsKey}
      open={open}
      onOpenChange={setOpen}
      title={id}
      eyebrow={`${p.label} · ${p.local ? 'on this computer' : p.base}`}
      summary={ready ? (p.local ? 'on this computer' : 'key stored') : p.config.enabled ? 'needs a key' : 'off'}
      flat
      actions={
        <>
          {p.default ? <Badge variant="accent">default</Badge> : null}
          <Badge variant={ready ? 'success' : p.config.enabled ? 'gold' : 'neutral'}>{ready ? (p.local ? 'local' : 'key stored') : p.config.enabled ? 'no key' : 'off'}</Badge>
        </>
      }
    >
      <div className="grid gap-4">
        {p.needsKey ? (
          <form
            className="flex flex-wrap gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (key.trim())
                run(api.aiSetKey(id, key), `${id} key stored; testing it…`).then((ok) => {
                  setKey('');
                  if (ok) void test();
                });
            }}
          >
            <Input className="min-w-[16rem] flex-1" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} placeholder={p.keyStored ? 'Replace the stored key' : 'Paste the API key'} aria-label={`${id} API key`} />
            <Button type="submit" variant="outline" disabled={!key.trim() || busy}><KeyRound className="h-4 w-4" aria-hidden="true" /> Store</Button>
            {p.keyStored ? <Button variant="ghost" disabled={busy} onClick={() => run(api.aiSetKey(id, null), `${id} key removed`)}>Remove key</Button> : null}
          </form>
        ) : (
          <p className="text-xs text-md">Runs on this computer; no key needed.</p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          {!p.default ? <Button size="sm" variant="outline" disabled={busy} onClick={() => save({ ...draft, provider: id, deepModel: p.config.deepModel ?? null, fastModel: p.config.fastModel ?? null }, `${id} is the default: the roles without a provider of their own use it`)}>Make default</Button> : null}
          <Button size="sm" variant="ghost" disabled={busy || !ready} onClick={() => api.aiModels(id).then(setModels).catch((e) => toast.error(errorMessage(e)))}>List models</Button>
          {models?.length ? (
            <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={testModel} onChange={(e) => setTestModel(e.target.value)} aria-label={`Model to test on ${id}`}>
              <option value="">{p.default ? 'the deep model' : 'the one Pitwall would pick'}</option>
              {models.map((m) => <option key={m.id} value={m.id}>{m.displayName || m.id}</option>)}
            </NativeSelect>
          ) : null}
          <Button size="sm" variant="outline" loading={testing} disabled={busy || !p.config.enabled} onClick={test} title="List the models, ask one a tiny question in JSON, and time both">
            <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Test
          </Button>
          <ToggleRow label={p.config.enabled ? 'on' : 'off'} checked={p.config.enabled} onChange={(e) => setEnabled(e.target.checked)} />
          {!p.builtin ? (
            <Button size="sm" variant="danger" disabled={busy} onClick={() => save({ ...draft, provider: p.default ? 'anthropic' : draft.provider, providers: draft.providers.filter((x) => x.id !== id) }, `Removed ${id}`)}>
              <Trash2 className="h-4 w-4" aria-hidden="true" /> Remove
            </Button>
          ) : null}
        </div>
        {probe ? (
          <div ref={result} className={cn('grid gap-1 border px-3 py-2 text-xs', probe.ok ? (probe.hint ? 'border-gold/50' : 'border-success/50') : 'border-danger/50')} aria-label={`Test of ${id}`}>
            <span className="flex flex-wrap items-center gap-2">
              <Badge variant={probe.ok ? (probe.hint ? 'gold' : 'success') : 'danger'}>{probe.ok ? (probe.hint ? 'works, slowly' : 'works') : 'does not work'}</Badge>
              <span className="font-data text-[11px] text-md">
                {probe.model ?? 'no model'} · {probe.modelsListed} model(s) listed in {(probe.listMs / 1000).toFixed(1)}s
                {probe.answerMs != null ? ` · answered in ${(probe.answerMs / 1000).toFixed(1)}s` : ''}
                {probe.structured ? ' · structured outputs' : ''}
              </span>
            </span>
            {probe.skipped?.length ? (
              <span className="text-md">
                Moved past {probe.skipped.length === 1 ? 'a model' : `${probe.skipped.length} models`} this key cannot use (the crew does the same):
                <ul className="mt-0.5 list-disc pl-4 text-[11px] text-lo">{probe.skipped.map((s) => <li key={s} className="break-words">{s}</li>)}</ul>
              </span>
            ) : null}
            {probe.error ? <span className="text-danger-ink">{probe.error}</span> : null}
            {probe.reply ? <code className="break-all font-data text-[10px] text-lo">{probe.reply}</code> : null}
            {probe.hint ? <span className="text-md">{probe.hint}</span> : null}
          </div>
        ) : null}
        {models || deep || fast ? (
          <div className="grid gap-3 md:grid-cols-2">
            <Field label="Deep (planning, critique, refinement)" hint="Every role on this provider uses it unless you chose a model for the role">
              <NativeSelect value={deep ?? ''} onFocus={listModels} onChange={(e) => setModels2({ deepModel: e.target.value || null }, 'Deep model saved: the roles on this provider use it')}>
                <option value="">Pitwall picks the newest most capable</option>
                {(models ?? []).map((m) => <option key={m.id} value={m.id}>{m.displayName || m.id}</option>)}
                {deep && !(models ?? []).some((m) => m.id === deep) ? <option value={deep}>{deep}</option> : null}
              </NativeSelect>
            </Field>
            <Field label="Fast (writing and summaries)">
              <NativeSelect value={fast ?? ''} onFocus={listModels} onChange={(e) => setModels2({ fastModel: e.target.value || null }, 'Fast model saved: the roles on this provider use it')}>
                <option value="">Same as deep</option>
                {(models ?? []).map((m) => <option key={m.id} value={m.id}>{m.displayName || m.id}</option>)}
                {fast && !(models ?? []).some((m) => m.id === fast) ? <option value={fast}>{fast}</option> : null}
              </NativeSelect>
            </Field>
            {aggregator ? <p className="text-[11px] text-lo md:col-span-2">One key for many vendors: with cross-review on, the Scrutineer and the Team Principal use another vendor's model here than the work they check.</p> : null}
          </div>
        ) : null}
      </div>
    </Panel>
  );
}

function Roles({ ai, draft, busy, run, save }: { ai: AiOverview; draft: AiSettings; busy: boolean; run: Run; save: (s: AiSettings, ok: string) => Promise<boolean> }) {
  const [models, setModels] = useState<Record<string, ModelInfo[]>>({});
  const usable = ai.providers.filter((p) => p.config.enabled && (p.keyStored || !p.needsKey));
  const load = (provider: string) => {
    if (models[provider]) return;
    api.aiModels(provider).then((m) => setModels((x) => ({ ...x, [provider]: m }))).catch(() => undefined);
  };
  return (
    <div className="grid gap-4">
      <Callout tone="accent">
        Each role can use its own provider and model, so different models do different jobs and check each other. Unset roles use the default provider{draft.crossReview ? '; with cross-review on, the Scrutineer and the Team Principal use another provider than the work they check' : ''}.{' '}
        <button type="button" className="underline" disabled={busy} onClick={() => save({ ...draft, crossReview: !draft.crossReview }, draft.crossReview ? 'Cross-review off' : 'Cross-review on')}>
          Turn cross-review {draft.crossReview ? 'off' : 'on'}
        </button>
      </Callout>
      <Card className="p-4" flat>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-sm text-hi">General model <span className="text-[11px] text-lo">· answers the buttons: Ask Pitwall, Explain, Write with AI, Python drafts and translation, field profiles</span></p>
        </div>
        <div className="mt-3 grid gap-3 sm:grid-cols-2">
          <Field label="Provider">
            <NativeSelect
              value={draft.generalProvider ?? ''}
              onChange={(e) => {
                const provider = e.target.value || null;
                if (provider) load(provider);
                save({ ...draft, generalProvider: provider, generalModel: null }, provider ? `General requests use ${provider}` : 'General requests use the role that answers them');
              }}
            >
              <option value="">Each role&apos;s provider, its fast model</option>
              {usable.map((p) => <option key={p.config.id} value={p.config.id}>{p.config.id}</option>)}
            </NativeSelect>
          </Field>
          <Field label="Model">
            <NativeSelect
              value={draft.generalModel ?? ''}
              onFocus={() => load(draft.generalProvider ?? draft.provider)}
              onChange={(e) => save({ ...draft, generalModel: e.target.value || null }, 'General model saved')}
            >
              <option value="">{draft.generalProvider ? 'The provider’s own (deep or fast by the request)' : 'Pitwall picks'}</option>
              {(models[draft.generalProvider ?? draft.provider] ?? []).map((m) => <option key={m.id} value={m.id}>{m.displayName || m.id}{modelCaveat(m.id) ? ' (slow or too small for buttons)' : ''}</option>)}
              {draft.generalModel && !(models[draft.generalProvider ?? draft.provider] ?? []).some((m) => m.id === draft.generalModel) ? <option value={draft.generalModel}>{draft.generalModel}</option> : null}
            </NativeSelect>
          </Field>
        </div>
        {draft.generalModel && modelCaveat(draft.generalModel) ? (
          <Callout tone="gold" className="mt-2 text-xs">
            {draft.generalModel}: {modelCaveat(draft.generalModel)}. Leave it to Pitwall, or choose a mid-size instruct model.
          </Callout>
        ) : null}
        <p className="mt-2 text-[11px] text-lo">Buttons use a quick model so they answer in seconds: unset, each provider&apos;s fast model (a flash, mini or mid-size one it lists, or the one you chose for the provider). Campaigns and missions keep each role&apos;s choice below. Every request is in the API log with the model that answered and how long it took.</p>
      </Card>
      <div className="grid gap-3 lg:grid-cols-2">
        {ai.roles.map((r) => (
          <Card key={r.role} className="p-4" flat>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="text-sm text-hi">{r.label} <span className="text-[11px] text-lo">· {r.tier} · {fmtInt(r.budget ?? ai.charters[r.role]?.budgetTokens ?? r.defaultBudget)} tokens per run</span></p>
              <ToggleRow label={r.enabled ? 'on' : 'off'} checked={r.enabled} onChange={(e) => run(api.aiSaveRole({ role: r.role, enabled: e.target.checked, provider: r.provider, model: r.model, budget: r.budget }), `${r.label} ${e.target.checked ? 'on' : 'off'}`)} />
            </div>
            <div className="mt-3 grid gap-3 sm:grid-cols-2">
              <Field label="Provider">
                <NativeSelect
                  value={r.provider ?? ''}
                  onChange={(e) => {
                    const provider = e.target.value || null;
                    if (provider) load(provider);
                    run(api.aiSaveRole({ role: r.role, enabled: r.enabled, provider, model: null, budget: r.budget }), `${r.label} uses ${provider ?? 'the default'}`);
                  }}
                >
                  <option value="">Default{r.role === 'scrutineer' || r.role === 'principal' ? ' (or cross-review)' : ''}</option>
                  {usable.map((p) => <option key={p.config.id} value={p.config.id}>{p.config.id}</option>)}
                </NativeSelect>
              </Field>
              <Field label="Model">
                <NativeSelect value={r.model ?? ''} onFocus={() => load(r.provider ?? r.routeProvider)} onChange={(e) => run(api.aiSaveRole({ role: r.role, enabled: r.enabled, provider: r.provider, model: e.target.value || null, budget: r.budget }), `${r.label} model saved`)}>
                  <option value="">{`${r.tier === 'deep' ? 'Deep' : 'Fast'}: ${r.model ? 'the provider’s' : r.routeModel ?? 'Pitwall picks'}`}</option>
                  {(models[r.provider ?? r.routeProvider] ?? []).map((m) => <option key={m.id} value={m.id}>{m.displayName || m.id}</option>)}
                  {r.model && !(models[r.provider ?? r.routeProvider] ?? []).some((m) => m.id === r.model) ? <option value={r.model}>{r.model}</option> : null}
                </NativeSelect>
              </Field>
            </div>
            <p className="mt-2 truncate text-[11px] text-md" title={r.routeNote}>
              Uses <span className="font-data text-hi">{r.routeProvider}{r.routeModel ? ` · ${r.routeModel}` : ''}</span> <span className="text-lo">· {r.routeNote}</span>
            </p>
            {r.sendsExpressions ? <p className="mt-1 text-[11px] text-gold-ink">Sees candidate expressions: needs “AI provider: with expressions” or a local model.</p> : null}
          </Card>
        ))}
      </div>
    </div>
  );
}

const lines = (v: string) => v.split('\n').map((s) => s.trim()).filter(Boolean);

function Charters({ ai, busy, run }: { ai: AiOverview; busy: boolean; run: Run }) {
  const [role, setRole] = useState(ai.roles[0]?.role ?? 'strategist');
  const [edit, setEdit] = useState<Charter | null>(null);
  const current = ai.charters[role];
  useEffect(() => setEdit(current ? { ...current } : null), [role, current]);
  if (!edit) return null;
  const list = (k: 'allowed' | 'outOfScope' | 'qualityBar' | 'askBefore', label: string, hint?: string) => (
    <Field label={label} hint={hint ?? 'One per line'}>
      <Textarea rows={4} value={edit[k].join('\n')} onChange={(e) => setEdit({ ...edit, [k]: lines(e.target.value) })} />
    </Field>
  );
  return (
    <div className="grid items-start gap-5 xl:grid-cols-[14rem_minmax(0,1fr)]">
      <nav className="grid gap-1" aria-label="Roles">
        {ai.roles.map((r) => (
          <button key={r.role} type="button" onClick={() => setRole(r.role)} className={`border px-3 py-2 text-left text-sm ${r.role === role ? 'border-accent text-accent-ink' : 'border-border text-md hover:border-border-hi'}`}>
            {r.label}
          </button>
        ))}
      </nav>
      <Card className="p-6">
        <p className="text-xs text-md">The assignment, the instructions (what is allowed, what is out of scope, how good the work must be) and the resources (only the tools listed). The system enforces tools, budgets and the hard limits: no agent can submit, spend beyond a budget, or use what the account may not.</p>
        <div className="mt-4 grid gap-4">
          <Field label="Assignment">
            <Textarea rows={2} value={edit.goal} onChange={(e) => setEdit({ ...edit, goal: e.target.value })} />
          </Field>
          <div className="grid gap-4 lg:grid-cols-2">
            {list('allowed', 'May do')}
            {list('outOfScope', 'Out of scope')}
            {list('qualityBar', 'Quality bar')}
            {list('askBefore', 'Leave to you')}
          </div>
          <div className="grid gap-4 md:grid-cols-3">
            <Field label="Stop when">
              <Input value={edit.stopWhen} onChange={(e) => setEdit({ ...edit, stopWhen: e.target.value })} />
            </Field>
            <Field label="Hands work to" hint="Comma-separated roles">
              <Input value={edit.handsOffTo.join(', ')} onChange={(e) => setEdit({ ...edit, handsOffTo: e.target.value.split(',').map((s) => s.trim()).filter(Boolean) })} />
            </Field>
            <Field label="Tokens per run">
              <Input type="number" min={1000} step={1000} value={edit.budgetTokens} onChange={(e) => setEdit({ ...edit, budgetTokens: Math.max(1000, Number(e.target.value) || 1000) })} />
            </Field>
          </div>
          {current.tools.length || edit.tools.length ? (
            <fieldset className="flex flex-wrap gap-3">
              <legend className="mb-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Tools</legend>
              {[...new Set([...current.tools, ...edit.tools])].map((t) => (
                <label key={t} className="flex items-center gap-2 text-xs text-md">
                  <input type="checkbox" checked={edit.tools.includes(t)} onChange={(e) => setEdit({ ...edit, tools: e.target.checked ? [...edit.tools, t] : edit.tools.filter((x) => x !== t) })} />
                  {t}
                </label>
              ))}
            </fieldset>
          ) : null}
          <div className="flex flex-wrap gap-2">
            <Button variant="accent" loading={busy} onClick={() => run(api.aiCharterSave(role, edit), 'Charter saved; it applies from the next run')}>Save charter</Button>
            <Button variant="ghost" disabled={busy} onClick={() => run(api.aiCharterSave(role, null), 'Default charter restored')}>
              <RotateCcw className="h-4 w-4" aria-hidden="true" /> Restore the default
            </Button>
          </div>
        </div>
      </Card>
    </div>
  );
}
