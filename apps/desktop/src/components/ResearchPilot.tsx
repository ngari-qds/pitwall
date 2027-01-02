import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ArrowRight, Bot, CheckCircle2, Globe2, X } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect } from '@pitwall/ui';
import { errorMessage, inTauri, type CheckRow } from '../ipc';
import { openAlpha, openData, openMissions, openSettings, openWorkspace } from '../lib/intent';
import { openBench, sendToDecorrelate, type WorkbenchMode } from '../lib/workbenchDraft';
import type { Screen } from './AppBar';
import { PilotAutonomy } from './PilotAutonomy';
import { PilotBrowser } from './PilotBrowser';
import { PilotSignedBrowser } from './PilotSignedBrowser';
import { PilotWorkflows } from './PilotWorkflows';

type Scope = { instrumentType: string; region: string; delay: number; universe: string };
type Evidence = {
  alphaId: string;
  scope: Scope | null;
  metrics: Record<string, number | null> | null;
  checks: CheckRow[];
};
type Capability = { id: string; screen: Screen; label: string; detail: string; effect: 'navigate' | 'brain' | 'browser' | 'local' | 'web' | 'run' };
type Run = { id: string; status: string; goal: string; budget: number; campaigns: number };
type Snapshot = { account: string; actions: Capability[]; evidence?: Evidence | null; scopes: Scope[]; latestRun?: Run | null };
type Reply = { answer: string; action?: string | null; source: string };
type WebReport = { provider: string; model: string; searches: number; report: unknown };
type Receipt = { label: string; message: string; missionId?: string; report?: WebReport };
type Approval = { action: Capability; context: { screen: Screen; alphaId: string | null }; account: string; run?: Run };

const scopeLabel = (s: Scope) => `${s.region} D${s.delay} · ${s.universe} · ${s.instrumentType}`;
const navigate = (screen: Screen) => window.dispatchEvent(new CustomEvent('pw:navigate', { detail: screen }));

function follow(action: Capability, alphaId?: string) {
  switch (action.id) {
    case 'inspect-alpha': if (alphaId) openAlpha(alphaId); return;
    case 'repair-alpha': if (alphaId) openWorkspace('repair', alphaId); return;
    case 'compare-alpha': if (alphaId) openWorkspace('compare', alphaId); return;
    case 'decorrelate-alpha': if (alphaId) { sendToDecorrelate(alphaId); navigate('workbench'); } return;
    case 'autopilot': openMissions('autopilot'); return;
    case 'compare': openWorkspace('compare'); return;
    case 'competitions': openWorkspace('competitions'); return;
    case 'scopes': openData('scopes'); return;
    case 'providers': openSettings('ai'); return;
    case 'workbench': openBench('alpha'); return;
    default:
      if (action.screen === 'workbench') openBench(action.id as WorkbenchMode);
      else navigate(action.screen);
  }
}

type View = { view: string; controls: string[]; alphaId: string; problem: boolean };
const emptyView: View = { view: '', controls: [], alphaId: '', problem: false };

function viewOf(screen: Screen): View {
  const root = document.querySelector<HTMLElement>(`[data-workspace="${screen}"]:not([hidden])`);
  if (!root) return emptyView;
  // Read visible semantics only. Form values and content from controls are never collected.
  const label = (el: HTMLElement) => (el.getAttribute('aria-label') || el.title || el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 80);
  const visible = (el: HTMLElement) => !el.closest('[hidden],[aria-hidden="true"]') && el.getClientRects().length > 0;
  const tab = [...root.querySelectorAll<HTMLElement>('[role="tab"][aria-selected="true"]')].find(visible);
  const controls = [...new Set([...root.querySelectorAll<HTMLElement>('button,[role="tab"]')]
    .filter(visible).slice(0, 60).map(label).filter(Boolean))].slice(0, 22);
  const entity = document.querySelector<HTMLElement>('[role="dialog"] [data-pilot-alpha]');
  const inline = [...root.querySelectorAll<HTMLElement>('[data-pilot-alpha]')].find(visible);
  return { view: tab ? label(tab) : '', controls, alphaId: (entity && visible(entity) ? entity : inline)?.dataset.pilotAlpha ?? '', problem: Boolean(root.querySelector('[data-pilot-problem]')) };
}

export function ResearchPilot({ screen }: { screen: Screen }) {
  const [open, setOpen] = useState(false);
  const [view, setView] = useState<View>(emptyView);
  const [alphaEntry, setAlphaEntry] = useState('');
  const [question, setQuestion] = useState('');
  const [useModel, setUseModel] = useState(false);
  const [share, setShare] = useState(false);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [reply, setReply] = useState<Reply | null>(null);
  const [approval, setApproval] = useState<Approval | null>(null);
  const pending = approval?.action;
  const [receipt, setReceipt] = useState<Receipt[]>([]);
  const [query, setQuery] = useState('');
  const [budget, setBudget] = useState('8');
  const [scopeIndex, setScopeIndex] = useState('');
  const [requesting, setRequesting] = useState(false);
  const [executing, setExecuting] = useState(false);
  const [error, setError] = useState('');
  const [revision, setRevision] = useState(0);
  const refreshLock = useRef(false);
  const title = useRef<HTMLHeadingElement>(null);
  const selection = alphaEntry || view.alphaId;
  const context = { screen, alphaId: selection || null };

  useEffect(() => {
    if (!inTauri) return;
    const toggle = () => setOpen((value) => !value);
    window.addEventListener('pw:research-pilot', toggle);
    return () => window.removeEventListener('pw:research-pilot', toggle);
  }, []);
  useEffect(() => {
    if (!open) return;
    title.current?.focus();
    const close = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && title.current?.closest('aside')?.contains(document.activeElement)) setOpen(false);
    };
    window.addEventListener('keydown', close);
    return () => window.removeEventListener('keydown', close);
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const capture = () => setView((old) => {
      const next = viewOf(screen);
      return old.view === next.view && old.alphaId === next.alphaId && old.problem === next.problem && old.controls.join('|') === next.controls.join('|') ? old : next;
    });
    capture();
    const interval = window.setInterval(capture, 750);
    return () => window.clearInterval(interval);
  }, [open, screen]);
  useEffect(() => {
    if (!open) return;
    let current = true;
    setSnapshot(null);
    setApproval(null);
    void invoke<Snapshot>('pilot_context', { context: { screen, alphaId: selection || null } })
      .then((data) => {
        if (!current) return;
        setSnapshot(data);
        const index = data.scopes.findIndex((item) => data.evidence?.scope && scopeLabel(data.evidence.scope) === scopeLabel(item));
        setScopeIndex(index >= 0 ? String(index) : data.scopes.length === 1 ? '0' : '');
      }, (reason) => { if (current) setError(errorMessage(reason)); });
    return () => { current = false; };
  }, [open, screen, selection, revision]);

  useEffect(() => { setShare(false); }, [selection]);

  async function ask(event: FormEvent) {
    event.preventDefault();
    if (requesting || !snapshot || !question.trim()) return;
    setRequesting(true);
    setError('');
    try {
      setReply(await invoke<Reply>('pilot_ask', { context, question, useModel, shareEvidence: useModel && share, activeView: view.view || null }));
    } catch (reason) { setError(errorMessage(reason)); }
    finally { setRequesting(false); }
  }

  function choose(action: Capability) {
    setError('');
    if (action.effect === 'navigate') {
      follow(action, snapshot?.evidence?.alphaId);
      setReceipt((old) => [{ label: action.label, message: 'Opened in Pitwall.' }, ...old].slice(0, 12));
      return;
    }
    if (!snapshot) return;
    setQuery(action.effect === 'browser' || action.effect === 'web' ? '' : question.slice(0, 200));
    setApproval({ action, context, account: snapshot.account, run: action.effect === 'run' ? snapshot.latestRun ?? undefined : undefined });
  }

  async function execute(event: FormEvent) {
    event.preventDefault();
    if (!pending || !approval || !snapshot || refreshLock.current) return;
    refreshLock.current = true;
    setExecuting(true);
    setError('');
    try {
      const scope = scopeIndex !== '' ? snapshot.scopes[Number(scopeIndex)] : undefined;
      const argument = pending.effect === 'local' ? JSON.stringify({ goal: query, budget: Number(budget), scope })
        : pending.effect === 'run' ? JSON.stringify(approval.run)
        : pending.effect === 'browser' || pending.effect === 'web' ? query : null;
      const result = await invoke<Omit<Receipt, 'label'>>('pilot_execute', { context: approval.context, account: approval.account, action: pending.id, argument });
      setReceipt((old) => [{ label: pending.label, ...result }, ...old].slice(0, 12));
      setApproval(null);
      if (['brain', 'local', 'run'].includes(pending.effect)) setRevision((old) => old + 1);
    } catch (reason) { setError(errorMessage(reason)); }
    finally { setExecuting(false); refreshLock.current = false; }
  }

  const here = snapshot?.actions.find((a) => a.screen === screen);
  const suggested = snapshot?.actions.find((a) => a.id === reply?.action);
  const fast = snapshot?.actions.filter((a) => a.effect !== 'navigate' || (a.screen === screen && a.id !== here?.id) || a.id.endsWith('-alpha')) ?? [];
  return <aside aria-labelledby="pilot-title" className={open ? "fixed bottom-2 right-2 top-10 z-40 flex w-[min(30rem,calc(100vw-1rem))] flex-col overflow-hidden rounded-md border border-border-hi bg-s1 shadow-card" : "hidden"}>
    <div className="flex items-center justify-between gap-2 border-b border-border bg-s2 px-3 py-2">
      <h2 ref={title} id="pilot-title" tabIndex={-1} className="flex items-center gap-2 font-semibold"><Bot className="h-4 w-4 text-accent" />Research Pilot</h2>
      <Button size="icon" variant="ghost" onClick={() => setOpen(false)} aria-label="Close Research Pilot"><X className="h-4 w-4" /></Button>
    </div>
    <div className="grid min-h-0 content-start gap-2 overflow-y-auto p-3">
      <Card flat className="grid min-w-0 gap-2 p-2.5">
        <div className="flex flex-wrap items-center gap-2 text-sm font-semibold">{here?.label ?? screen}{view.view && view.view !== here?.label ? <Badge>{view.view}</Badge> : null}</div>
        <p className="text-xs text-md">{here?.detail ?? 'Reading the workspace…'}</p>
        {view.problem ? <Callout tone="gold">The active workspace hit an error. Open Problems from the top bar or use Try again on the screen.</Callout> : null}
        {view.controls.length ? <details className="text-xs text-md"><summary className="cursor-pointer">Visible controls ({view.controls.length})</summary><p className="mt-1 break-words">{view.controls.join(' · ')}</p></details> : null}
        <Field label="Inspect cached alpha by ID"><Input value={alphaEntry} placeholder={view.alphaId || 'Optional alpha ID'} maxLength={32} onChange={(e) => setAlphaEntry(e.target.value.trim())} /></Field>
        {selection && snapshot && !snapshot.evidence ? <p className="text-xs text-md">No cached alpha was found for this ID.</p> : null}
        {snapshot?.evidence ? <details open className="min-w-0 border-t border-border pt-2 text-xs">
          <summary className="cursor-pointer font-semibold">Evidence for {snapshot.evidence.alphaId}</summary>
          {snapshot.evidence.scope ? <p className="my-1 text-md">{scopeLabel(snapshot.evidence.scope)}</p> : null}
          <div className="flex flex-wrap gap-2 font-data text-md">
            {Object.entries(snapshot.evidence.metrics ?? {}).filter(([, value]) => value != null).map(([name, value]) => <span key={name}>{name} {value?.toFixed(3)}</span>)}
          </div>
          {snapshot.evidence.checks.filter((c) => /fail|warn/i.test(c.result ?? '')).map((c) => <p className="my-1 break-words" key={c.name}>{c.name.replaceAll('_', ' ')} · {c.result} · measured {c.value ?? '—'} · limit {c.limit ?? '—'}</p>)}
        </details> : null}
      </Card>
      <form onSubmit={(e) => void ask(e)} className="grid gap-2 rounded border border-border p-2.5">
        <Field label="Ask about this workspace"><Input value={question} maxLength={1200} onChange={(e) => setQuestion(e.target.value)} placeholder="What should I check next?" /></Field>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Checkbox label="Use configured AI model" checked={useModel} onChange={(e) => { setUseModel(e.target.checked); if (!e.target.checked) setShare(false); }} />
          <Button type="submit" size="sm" variant="accent" loading={requesting} disabled={!snapshot || !question.trim()}>Ask Pilot</Button>
        </div>
        {useModel && snapshot?.evidence ? <Checkbox label="Share selected alpha ID, metrics and saved checks with this model" checked={share} onChange={(e) => setShare(e.target.checked)} /> : null}
      </form>
      {reply ? <Card flat className="grid gap-2 p-2.5"><Badge>{reply.source}</Badge><p className="whitespace-pre-wrap break-words text-sm">{reply.answer}</p>{suggested ? <Button size="sm" variant="outline" className="justify-self-start" onClick={() => choose(suggested)}>{suggested.label}<ArrowRight className="h-3.5 w-3.5" /></Button> : null}</Card> : null}
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {pending ? <form onSubmit={(e) => void execute(e)} className="grid gap-2 rounded border border-accent/50 p-2.5">
        <strong className="text-sm">{pending.label}</strong><p className="text-xs text-md">{pending.detail}</p>
        {pending.effect === 'browser' || pending.effect === 'web' ? <Field label={pending.effect === 'web' ? 'Public research question' : 'Public search query'}><Input value={query} onChange={(e) => setQuery(e.target.value)} maxLength={pending.effect === 'web' ? 400 : 200} /></Field> : null}
        {approval?.run ? <p className="text-xs text-md">{approval.run.goal} · up to {approval.run.budget} simulations · {approval.run.campaigns} campaigns</p> : null}
        {pending.effect === 'local' ? <>
          <Field label="Research goal"><Input value={query} onChange={(e) => setQuery(e.target.value)} maxLength={200} /></Field>
          <div className="grid grid-cols-[minmax(0,1fr)_5rem] gap-2">
            <Field label="Mounted scope"><NativeSelect value={scopeIndex} onChange={(e) => setScopeIndex(e.target.value)}><option value="">Choose scope</option>{snapshot?.scopes.map((s, i) => <option key={scopeLabel(s)} value={i}>{scopeLabel(s)}</option>)}</NativeSelect></Field>
            <Field label="Sim limit"><Input inputMode="numeric" value={budget} onChange={(e) => setBudget(e.target.value)} /></Field>
          </div>
        </> : null}
        <div className="flex flex-wrap gap-2">
          <Button size="sm" type="submit" variant="accent" loading={executing} disabled={((['browser', 'web', 'local'].includes(pending.effect)) && !query.trim()) || (pending.effect === 'local' && scopeIndex === '')}>Confirm action</Button>
          <Button size="sm" variant="ghost" type="button" disabled={executing} onClick={() => setApproval(null)}>Cancel</Button>
        </div>
      </form> : null}
      <PilotAutonomy active={open} scopes={snapshot?.scopes ?? []} />
      <PilotWorkflows scopes={snapshot?.scopes ?? []} allowed={snapshot?.actions.map((a) => a.id) ?? []} selectedAlpha={snapshot?.evidence?.alphaId} />
      <PilotSignedBrowser onUseSource={() => setOpen(false)} />
      <PilotBrowser />
      {snapshot?.latestRun ? <Card flat className="grid gap-2 p-2.5">
        <div className="flex flex-wrap justify-between gap-2"><h3 className="text-sm font-semibold">Latest Pilot experiment</h3><Badge>{snapshot.latestRun.status}</Badge></div>
        <p className="break-words text-xs text-md">{snapshot.latestRun.goal} · up to {snapshot.latestRun.budget} simulations</p>
        <div className="flex flex-wrap gap-1.5">
          <Button size="sm" variant="outline" onClick={() => openMissions('missions', snapshot.latestRun?.id)}>Review plan and results</Button>
          <Button size="sm" variant="ghost" onClick={() => setRevision((old) => old + 1)}>Refresh status</Button>
          {(snapshot.latestRun.status === 'draft' ? ['start'] : snapshot.latestRun.status === 'running' ? ['pause', 'stop'] : snapshot.latestRun.status === 'paused' ? ['resume', 'stop'] : []).map((command) => <Button
            key={command} size="sm" variant="outline" className="capitalize"
            onClick={() => choose({ id: `${command}-run`, screen: 'missions', label: `${command} experiment`, detail: 'Apply to the saved Pilot experiment through the existing Mission Control scheduler.', effect: 'run' })}
          >{command}</Button>)}
        </div>
      </Card> : null}
      {fast.length ? <Card flat className="grid gap-2 p-2.5"><h3 className="text-sm font-semibold">Actions</h3><div className="flex flex-wrap gap-1.5">
        {fast.map((a) => <Button key={a.id} size="sm" variant="outline" onClick={() => choose(a)}>{a.effect === 'browser' ? <Globe2 className="h-3.5 w-3.5" /> : null}{a.label}</Button>)}
      </div></Card> : null}
      <details className="rounded border border-border p-2.5 text-xs"><summary className="cursor-pointer font-semibold">Open any available workspace</summary><div className="mt-2 flex flex-wrap gap-1.5">
        {snapshot?.actions.filter((a) => a.effect === 'navigate' && !a.id.endsWith('-alpha')).map((a) => <Button key={a.id} size="sm" variant="ghost" onClick={() => choose(a)} title={a.detail}>{a.label}</Button>)}
      </div></details>
      {receipt.length ? <Card flat className="grid gap-1.5 p-2.5"><h3 className="text-sm font-semibold">This session</h3>
        {receipt.map((r, i) => <div key={i} className="flex items-start gap-1.5 text-xs"><CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-accent" /><div><strong>{r.label}</strong> · {r.message}{r.report ? <details className="mt-1"><summary className="cursor-pointer">{r.report.model} · {r.report.searches} searches</summary><pre className="mt-1 max-h-48 overflow-y-auto whitespace-pre-wrap break-words">{JSON.stringify(r.report.report, null, 2)}</pre></details> : null}{r.missionId ? <Button size="sm" variant="ghost" onClick={() => openMissions('missions', r.missionId)}>Open experiment</Button> : null}</div></div>)}
      </Card> : null}
    </div>
  </aside>;
}
