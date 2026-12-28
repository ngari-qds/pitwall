import { useMemo, useState, type ReactNode } from 'react';
import { Badge, Button, Card, Checkbox, EmptyState, Input, NativeSelect, Textarea, cn } from '@pitwall/ui';
import { Check, Database, GitBranch, Layers, ListOrdered, PenLine, Play, Settings2, Sigma, Sparkles, Waves, X, type LucideIcon } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type CatalogScope, type DataChoice, type DataStrategy, type Idea, type IdeaKind } from '../../ipc';
import { STRATEGIES } from '../../lib/strategies';
import { useRemembered } from '../../lib/useRemembered';
import { recall, remember, runJob, useJob, useLanded } from '../../lib/kept';
import { openQueue } from '../../lib/intent';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { ANY_DATA, DataPicker, dataSummary } from '../../components/DataPicker';
import { Drawer } from '../../components/Drawer';
import { sweepSettings, useSweep } from '../../components/Sweep';
import { AlphaSettingsBar, useSettingsPlan } from '../../components/SettingsPlan';
import { useThemes } from '../../components/ThemeSelect';
import { AiNotice, useCrew } from '../../components/AiNotice';
import { useSimContext } from '../../lib/simContext';
import { SHARED_GRAMMAR_METHODS } from '../../lib/sharedResearchMethods';

const KINDS: { value: string; label: string; hint: string; icon: LucideIcon }[] = [
  { value: 'nesting', label: 'Nesting', hint: 'cross-sectional of time-series, within groups, pairs', icon: Layers },
  { value: 'arithmetic', label: 'Arithmetic', hint: 'crossovers, spreads, ratios, products, blends', icon: Sigma },
  { value: 'transform', label: 'Transforms', hint: 'abs, log of positive data, hump, neutralized against another field', icon: Waves },
  { value: 'logic', label: 'Logic', hint: 'if_else, &&, trade_when on events', icon: GitBranch },
  ...SHARED_GRAMMAR_METHODS.map(({ id, label, hint }) => ({ value: id, label, hint, icon: Sigma })),
];

const STRUCTURES: { value: string; label: string; hint: string }[] = [
  { value: 'singleField', label: 'Single field', hint: 'one data field' },
  { value: 'singleDataset', label: 'Single dataset', hint: 'two fields of one dataset' },
  { value: 'crossDataset', label: 'Cross dataset', hint: 'two fields from different datasets' },
];

/** The most simulations one action queues; the rest stay chosen for the next one. */
/** Simulations sent to the queue per request (a bigger choice goes in several). */
const CHUNK = 1_000;

const KIND_LABEL: Record<IdeaKind, string> = { nesting: 'nesting', arithmetic: 'arithmetic', transform: 'transform', logic: 'logic', template: 'template', ai: 'AI Engineer' };
const KIND_TONE: Record<IdeaKind, 'accent' | 'neutral' | 'gold' | 'success'> = { nesting: 'neutral', arithmetic: 'accent', transform: 'gold', logic: 'success', template: 'neutral', ai: 'accent' };

/**
 * Invent: Pitwall drafts new expressions for a scope from your own operators, without AI and
 * without spending a simulation: operators nested, signals combined with arithmetic, transformed,
 * or gated by logic and conditions, on the data you choose (categories, datasets, fields). Each
 * idea is checked like a Workbench simulation and has never been simulated before; you pick which
 * ones to send. Three setup cards on top, each opening its detail at the side; the ideas below.
 */
export function InventBench(_: { onOpenQueue?: () => void }) {
  // The scope and settings you research in, shared with the other benches and remembered.
  const [settings, setSettings] = useSimContext('REGULAR');
  const [kinds, setKinds] = useRemembered<string[]>('workbench.invent.kinds', []);
  const [structures, setStructures] = useRemembered<string[]>('workbench.invent.structures', []);
  const [strategy, setStrategy] = useRemembered<DataStrategy>('workbench.invent.strategy', 'balanced');
  const [count, setCount] = useRemembered('workbench.invent.count', 12);
  const [templates, setTemplates] = useRemembered('workbench.invent.templates', false);
  const [useAi, setUseAi] = useRemembered('workbench.invent.ai', true);
  const [theme, setTheme] = useRemembered<string | null>('workbench.invent.theme', null);
  const themes = useThemes();
  const [byCrew] = useRemembered<string | null>('workbench.invent.byCrew', null);
  const crew = useCrew();
  const [data, setData] = useRemembered<DataChoice>('workbench.invent.data', ANY_DATA);
  const [ideas, setIdeas] = useRemembered<Idea[] | null>('workbench.invent.ideas', null);
  const [chosen, setChosen] = useState<Set<number>>(() => fresh(ideas ?? []));
  const [busy, setBusy] = useState<string | null>(null);
  const [sweep, setSweep] = useSweep('invent');
  const [plan, setPlan] = useSettingsPlan('invent');
  // How many of the chosen to simulate now (empty: all of them).
  const [atMost, setAtMost] = useRemembered('workbench.invent.atMost', '');
  const [drawer, setDrawer] = useState<'settings' | 'data' | null>(null);
  // An idea being edited in place: its index and the text so far.
  const [editing, setEditing] = useState<{ n: number; text: string } | null>(null);
  const scope: CatalogScope | null = settings ? { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe } : null;

  // Drafting keeps going when you leave Invent: the ideas land in this list, chosen, either way.
  const inventing = useJob('invent');
  useLanded('invent', () => setChosen(fresh(recall<Idea[]>('workbench.invent.ideas') ?? [])));

  async function invent() {
    if (!settings) return;
    const ai = useAi && crew.ai;
    try {
      await runJob('invent', () => api.workbenchInvent({ settings, count, strategy, ...data, kinds, structures, templates, ai, theme, seed: Date.now() % 1_000_000 }), (res) => {
        const out = res.ideas;
        remember('workbench.invent.ideas', out);
        remember('workbench.invent.byCrew', ai ? `${res.aiIdeas} by the AI Engineer (${res.crew})${res.aiDropped ? `, ${res.aiDropped} of its drafts dropped by the checks` : ''}${res.aiIdeas < out.length ? `; ${out.length - res.aiIdeas} by the rules` : ''}` : null);
        if (!out.length) toast.error(res.notes?.length ? res.notes.join(' ') : 'Nothing new could be drafted with these choices; widen the data, the structures or the kinds of idea.', { duration: 8000 });
        else if (!res.aiIdeas && !res.aiError) toast.success(`${out.length} idea(s) in Workbench → Invent, the new ones chosen`, { id: 'invent' });
      });
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  async function simulate() {
    if (!settings || !ideas) return;
    const cap = Number(atMost) > 0 ? Number(atMost) : Infinity;
    const list = ideas.filter((_, n) => chosen.has(n)).slice(0, Number.isFinite(cap) ? cap : undefined);
    if (!list.length) return;
    setBusy('run');
    try {
      // Each idea its settings by the plan, then in every setting chosen under "Also try in".
      const bases = plan.mode === 'same' ? list.map(() => settings) : await api.settingsAllocate(settings, list.map((i) => i.expression), plan);
      const requests = list.flatMap((i, n) => sweepSettings(bases[n] ?? settings, sweep).map((s) => ({ expression: i.expression, settings: s, label: `invent · ${i.kind}` })));
      const q = [];
      for (let k = 0; k < requests.length; k += CHUNK) q.push(...(await api.simQueue(requests.slice(k, k + CHUNK), false)));
      const queued = q.filter((x) => x.trialId).length;
      const reused = q.filter((x) => x.reused).length;
      const failed = q.filter((x) => x.error).length;
      toast.success(`${queued} queued${reused ? `, ${reused} reused an earlier result` : ''}${failed ? `, ${failed} not sent` : ''}. Follow them in Queue.`);
      // What was sent is no longer an idea to choose from.
      const sent = new Set(list.map((i) => i.expression));
      const stillChosen = new Set(ideas.filter((i, n) => chosen.has(n) && !sent.has(i.expression)).map((i) => i.expression));
      const rest = ideas.filter((i) => !sent.has(i.expression));
      setIdeas(rest);
      setChosen(new Set(rest.map((i, n) => (stillChosen.has(i.expression) ? n : -1)).filter((n) => n >= 0)));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  /** Keeps an edited idea: checked again like any other before it can be chosen. */
  async function keepEdit() {
    if (!editing || !ideas || !settings) return;
    const text = editing.text.trim();
    const old = ideas[editing.n];
    if (!old || !text) return;
    if (text === old.expression) {
      setEditing(null);
      return;
    }
    if (ideas.some((x, n) => n !== editing.n && x.expression === text)) {
      toast.error('That expression is already in the list.');
      return;
    }
    setBusy('edit');
    try {
      const preflight = await api.simPreflight({ expression: text, settings });
      const next = ideas.map((x, n) => (n === editing.n ? { ...x, expression: text, preflight, rationale: x.rationale.endsWith('(edited)') ? x.rationale : `${x.rationale} (edited)` } : x));
      setIdeas(next);
      setChosen((c) => {
        const out = new Set(c);
        if (preflight.simulatable && !preflight.duplicate) out.add(editing.n);
        else out.delete(editing.n);
        return out;
      });
      setEditing(null);
      if (!preflight.simulatable) toast.error(preflight.parts[0]?.firstError ?? 'It does not compile yet.');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  const byKind = useMemo(() => {
    const m = new Map<IdeaKind, number>();
    for (const i of ideas ?? []) m.set(i.kind, (m.get(i.kind) ?? 0) + 1);
    return [...m.entries()];
  }, [ideas]);
  const perIdea = settings ? sweepSettings(settings, sweep).length : 1;
  const cost = (ideas ?? []).filter((x, n) => chosen.has(n) && !x.preflight.duplicate).length * perIdea;
  const toggle = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  const chip = (on: boolean) => cn('ah-focus-ring inline-flex min-w-0 items-center gap-1.5 border px-2 py-1 text-xs', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi');

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      {/* The form loads the account's settings even while its drawer is closed. */}
      {drawer !== 'settings' ? (
        <div hidden>
          <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
        </div>
      ) : null}

      <div className="grid min-w-0 gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_minmax(0,1.4fr)]">
        <SetupCard step="1" title="Scope & settings" icon={Settings2} summary={settingsSummary(settings)} action="Change" onAction={() => setDrawer('settings')} />
        <SetupCard step="2" title="Data" icon={Database} summary={dataSummary(data)} action="Choose" onAction={() => setDrawer('data')}>
          <label className="mt-1.5 flex items-center gap-2 text-[11px] text-lo">
            Fields by
            <NativeSelect className="min-h-7 w-auto py-0 text-xs" value={strategy} onChange={(e) => setStrategy(e.target.value as DataStrategy)} aria-label="How fields are chosen">
              {STRATEGIES.map((s) => (
                <option key={s.value} value={s.value}>
                  {s.label}
                </option>
              ))}
            </NativeSelect>
          </label>
        </SetupCard>
        <Card className="grid min-w-0 content-start gap-2 p-3">
          <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">3 · Ideas {kinds.length ? '' : '(any kind)'}</p>
          <div className="flex min-w-0 flex-wrap gap-1.5">
            {KINDS.map((k) => {
              const Icon = k.icon;
              return (
                <button key={k.value} type="button" aria-pressed={kinds.includes(k.value)} title={k.hint} onClick={() => setKinds((x) => toggle(x, k.value))} className={chip(kinds.includes(k.value))}>
                  <Icon className="h-3.5 w-3.5 shrink-0" aria-hidden="true" /> {k.label}
                </button>
              );
            })}
          </div>
          <div className="flex min-w-0 flex-wrap gap-1.5">
            {STRUCTURES.map((s) => (
              <button key={s.value} type="button" aria-pressed={structures.includes(s.value)} title={s.hint} onClick={() => setStructures((x) => toggle(x, s.value))} className={chip(structures.includes(s.value))}>
                {s.label}
              </button>
            ))}
          </div>
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <label className="flex items-center gap-1.5 text-xs text-md">
              How many
              <Input className="h-8 w-20 text-xs" type="number" min={1} max={10000} value={count} onChange={(e) => setCount(Math.max(1, Math.min(10000, Number(e.target.value) || 1)))} />
            </label>
            <label className="flex items-center gap-1.5 text-xs text-md" title={themes.find((t) => t.id === theme)?.description ?? 'No theme: only the structures and data bound the ideas'}>
              Theme
              <NativeSelect className="min-h-7 w-auto py-0 text-xs" value={theme ?? ''} onChange={(e) => setTheme(e.target.value || null)} aria-label="Theme">
                <option value="">none</option>
                {themes.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.label}
                  </option>
                ))}
              </NativeSelect>
            </label>
            <Checkbox className="min-h-0" label="Templates too" checked={templates} onChange={(e) => setTemplates(e.target.checked)} />
            <Checkbox
              className="min-h-0"
              label="AI Engineer"
              title={crew.ai ? `${crew.crew} drafts the ideas, split across the structures you chose, each checked like every other idea; the rules draft what it does not` : 'No AI provider is connected: the rules draft every idea'}
              checked={useAi && crew.ai}
              disabled={!crew.ai}
              onChange={(e) => setUseAi(e.target.checked)}
            />
            <Button className="ml-auto" size="sm" variant="accent" loading={inventing} disabled={!settings || inventing || busy !== null} onClick={invent}>
              <Sparkles className="h-4 w-4" aria-hidden="true" /> Invent {count}
            </Button>
          </div>
        </Card>
      </div>

      <Card className="flex min-h-0 min-w-0 flex-1 flex-col gap-3 p-4">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <h3 className="font-display text-xl font-bold uppercase leading-none text-hi">Ideas</h3>
          {byKind.map(([k, n]) => (
            <Badge key={k} variant={KIND_TONE[k]}>
              {n} {KIND_LABEL[k]}
            </Badge>
          ))}
          {byCrew ? <span className="text-[11px] text-lo">{byCrew}</span> : null}
          <Button className="ml-auto" size="sm" variant="ghost" onClick={() => openQueue('invent')}>
            <ListOrdered className="h-4 w-4" aria-hidden="true" /> Queue
          </Button>
        </div>
        {!ideas ? (
          <div className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto">
            <AiNotice what="The AI Engineer's ideas" />
            <EmptyState title="No ideas yet" body="Set the scope, the data and the kinds of idea above, then Invent. Every idea is checked against your operators before you see it; nothing is simulated until you choose." />
          </div>
        ) : ideas.length === 0 ? (
          <p className="text-sm text-md">Nothing left to choose. Invent again for more.</p>
        ) : (
          <ul className="grid min-h-0 flex-1 content-start gap-1.5 overflow-y-auto pr-1" aria-label="Ideas">
            {ideas.map((i, n) => {
              const pf = i.preflight;
              const first = pf.parts[0]?.firstError;
              return (
                <li key={i.expression} className={cn('flex min-w-0 items-start gap-2 border px-2.5 py-2', chosen.has(n) ? 'border-accent/50' : 'border-border')}>
                  <Checkbox
                    className="min-h-0"
                    label=""
                    aria-label={`Choose ${i.expression}`}
                    checked={chosen.has(n)}
                    disabled={!pf.simulatable}
                    onChange={(e) =>
                      setChosen((c) => {
                        const next = new Set(c);
                        if (e.target.checked) next.add(n);
                        else next.delete(n);
                        return next;
                      })
                    }
                  />
                  <div className="grid min-w-0 flex-1 gap-1">
                    {editing?.n === n ? (
                      <div className="grid gap-1.5">
                        <Textarea
                          autoFocus
                          rows={2}
                          className="font-data text-xs"
                          value={editing.text}
                          onChange={(e) => setEditing({ n, text: e.target.value })}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) void keepEdit();
                            if (e.key === 'Escape') setEditing(null);
                          }}
                          aria-label="Edit the expression"
                        />
                        <span className="flex items-center gap-1.5">
                          <Button size="sm" variant="accent" loading={busy === 'edit'} disabled={!editing.text.trim()} onClick={keepEdit}>
                            <Check className="h-3.5 w-3.5" aria-hidden="true" /> Check and keep
                          </Button>
                          <Button size="sm" variant="ghost" onClick={() => setEditing(null)}>
                            <X className="h-3.5 w-3.5" aria-hidden="true" /> Cancel
                          </Button>
                          <span className="text-[10px] text-lo">Ctrl+Enter keeps it · checked like every idea before it can be chosen</span>
                        </span>
                      </div>
                    ) : (
                      <code className="break-all font-data text-xs text-hi">{i.expression}</code>
                    )}
                    <p className="text-[11px] text-md">{i.rationale}</p>
                    <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                      <Badge variant={KIND_TONE[i.kind]}>{KIND_LABEL[i.kind]}</Badge>
                      {pf.structure ? <Badge variant="neutral">{pf.structure}</Badge> : null}
                      {pf.simulatable ? null : <Badge variant="danger">does not compile</Badge>}
                      {pf.duplicate ? <Badge variant="gold">simulated before</Badge> : null}
                      {pf.nearSubmitted ? <Badge variant="gold" title={pf.nearSubmitted.why}>near a submitted alpha</Badge> : null}
                      <span className="min-w-0 truncate font-data text-[10px] text-lo">{i.fields.join(' · ')}</span>
                    </div>
                    {!pf.simulatable && first ? <p className="break-words text-xs text-danger-ink">{first}</p> : null}
                  </div>
                  {editing?.n === n ? null : (
                    <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => setEditing({ n, text: i.expression })} title="Edit it here" aria-label={`Edit ${i.expression}`}>
                      <PenLine className="h-3.5 w-3.5" aria-hidden="true" />
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
        {ideas?.length ? (
          <div className="flex min-w-0 flex-wrap items-center gap-2 border-t border-border pt-3">
            {settings ? <AlphaSettingsBar className="w-full" base={settings} plan={plan} onPlan={setPlan} sweep={sweep} onSweep={setSweep} /> : null}
            <Button variant="fire" loading={busy === 'run'} disabled={!chosen.size || busy !== null || editing !== null} onClick={simulate}>
              <Play className="h-4 w-4" aria-hidden="true" /> Simulate {chosen.size ? Math.min(Number(atMost) > 0 ? Number(atMost) : chosen.size, chosen.size) * perIdea : ''}
            </Button>
            <label className="flex items-center gap-1 text-[11px] text-lo">
              at most
              <Input className="h-7 w-20 py-0 text-xs" inputMode="numeric" value={atMost} onChange={(e) => setAtMost(e.target.value.replace(/\D/g, ''))} placeholder="all" aria-label="Simulate at most this many of the chosen" />
            </label>
            <Button size="sm" variant="ghost" onClick={() => setChosen(fresh(ideas))}>
              All new
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setChosen(new Set())}>
              None
            </Button>
            <span className="text-xs text-lo">
              costs {Number(atMost) > 0 ? Math.min(cost, Number(atMost) * perIdea) : cost} simulation(s){Number(atMost) > 0 && chosen.size > Number(atMost) ? ` · the other ${chosen.size - Number(atMost)} stay chosen` : ''}
            </span>
          </div>
        ) : null}
      </Card>

      <Drawer open={drawer === 'settings'} title="Scope & settings" subtitle="The region, delay and universe say where the data comes from" onClose={() => setDrawer(null)}>
        <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
      </Drawer>
      <Drawer open={drawer === 'data'} title="Data" subtitle={`For ${settingsSummary(settings)}`} onClose={() => setDrawer(null)} footer={<p className="text-xs text-md">{dataSummary(data)}</p>}>
        <DataPicker scope={scope} value={data} onChange={setData} />
      </Drawer>
    </div>
  );
}

/** One setup step: what it is set to now, and the button that opens its detail. */
function SetupCard({ step, title, icon: Icon, summary, action, onAction, children }: { step: string; title: string; icon: LucideIcon; summary: string; action: string; onAction: () => void; children?: ReactNode }) {
  return (
    <Card className="grid min-w-0 content-start gap-1 p-3">
      <div className="flex min-w-0 items-center justify-between gap-2">
        <p className="flex min-w-0 items-center gap-1.5 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">
          <Icon className="h-3.5 w-3.5 shrink-0 text-accent-ink" aria-hidden="true" /> {step} · {title}
        </p>
        <Button size="sm" variant="outline" onClick={onAction}>
          {action}
        </Button>
      </div>
      <p className="line-clamp-2 text-xs text-hi" title={summary}>
        {summary}
      </p>
      {children}
    </Card>
  );
}

/** The ideas that compile and are new: chosen by default. */
function fresh(ideas: Idea[]): Set<number> {
  return new Set(ideas.map((x, n) => (x.preflight.simulatable && !x.preflight.duplicate && !x.preflight.nearSubmitted ? n : -1)).filter((n) => n >= 0));
}
