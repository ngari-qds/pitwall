import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Card, EmptyState, PageHeader, Skeleton, Tabs } from '@pitwall/ui';
import { Activity, ClipboardList, Eye, FileText, Lock, ScrollText } from 'lucide-react';
import toast from '../lib/toast';
import { api, errorMessage, inTauri, type HypothesisDraft, type HypothesisView, type LedgerOverview } from '../ipc';
import { invoke } from '@tauri-apps/api/core';
import { KEYS, STATUS_TONE, UNFILED } from '../lib/hypothesis';
import { useRemembered } from '../lib/useRemembered';
import { fmtTime } from './mission/shared';
import { BudgetBar, HypothesisList } from './research/HypothesisList';
import { PlanForm, PlanRecord } from './research/PlanForm';
import { TrialsTable } from './research/TrialsTable';
import { IntegrityCard } from './research/IntegrityCard';
import { Log } from './research/Log';
import { Decide, STATUS_OF, type Action } from './research/Decide';
import { Unfiled } from './research/Unfiled';
import { ScreenGuide } from '../components/ScreenGuide';
import { useScreenActive } from '../lib/screenActive';
import { Drawer } from '../components/Drawer';
import { WebResearch } from './research/WebResearch';
import { CommunityNotes } from './research/CommunityNotes';
import { ExperimentEvidence } from '../components/ExperimentEvidence';
import { useDestination } from '../lib/useDestination';
import { take } from '../lib/intent';

type Tab = 'plan' | 'trials' | 'integrity' | 'log';
const NEW = '@new';

/**
 * Research: the ledger. Write a hypothesis before simulating, seal it, simulate under it, and see
 * how much of the best result survives the search. Every try counts, looking at the held-out
 * period is on the record, and decisions keep their reasons. Trials run without a hypothesis wait
 * in the unfiled inbox until an idea claims them.
 */
export function Research() {
  const [destination, setDestination] = useDestination('research');
  const [overview, setOverview] = useState<LedgerOverview | null>(null);
  const [selected, setSelected] = useRemembered<string | null>(KEYS.selected, null);
  const [view, setView] = useState<HypothesisView | null>(null);
  const [tab, setTab] = useRemembered<Tab>('research.tab', 'plan');
  const [busy, setBusy] = useState(false);
  const [webOpen, setWebOpen] = useState(false);
  const [webSource, setWebSource] = useState<{ url: string } | null>(null);
  const [communityOpen, setCommunityOpen] = useState(false);
  const [communityAccess, setCommunityAccess] = useState(false);

  const loadOverview = useCallback(() => {
    api
      .ledgerOverview()
      .then(setOverview)
      .catch((e) => toast.error(errorMessage(e)));
  }, []);
  // Read again each time Research shows (simulations elsewhere add trials).
  const screenActive = useScreenActive();
  useEffect(() => {
    const open = (url: string | null) => {
      if (!url) return;
      setWebSource({ url });
      setWebOpen(true);
    };
    const receive = (event: Event) => open(take<string>('research.source') ?? (event as CustomEvent<string>).detail);
    window.addEventListener('pw:research-source', receive);
    open(take<string>('research.source'));
    return () => window.removeEventListener('pw:research-source', receive);
  }, []);
  useEffect(() => {
    if (!screenActive || !inTauri) return;
    let live = true;
    void invoke<boolean>('community_access').then((allowed) => { if (live) setCommunityAccess(allowed); }, () => { if (live) setCommunityAccess(false); });
    return () => { live = false; };
  }, [screenActive]);
  useEffect(() => {
    if (screenActive) loadOverview();
  }, [loadOverview, screenActive]);

  // Another screen may open a hypothesis here.
  useEffect(() => {
    const reload = () => {
      try {
        const raw = window.localStorage.getItem(`pw.${KEYS.selected}`);
        if (raw !== null) setSelected(JSON.parse(raw) as string);
      } catch {
        // Keep the current selection.
      }
    };
    window.addEventListener('pw:research-selected', reload);
    return () => window.removeEventListener('pw:research-selected', reload);
  }, [setSelected]);

  const isHypothesis = !!selected && selected !== UNFILED && selected !== NEW;
  useEffect(() => {
    if (!isHypothesis) {
      setView(null);
      return;
    }
    let live = true;
    api
      .ledgerHypothesis(selected)
      .then((v) => live && setView(v))
      .catch((e) => {
        if (!live) return;
        setView(null);
        setSelected(null);
        toast.error(errorMessage(e));
      });
    return () => {
      live = false;
    };
  }, [selected, isHypothesis, setSelected]);

  // Pick something to show the first time.
  useEffect(() => {
    if (selected || !overview) return;
    const first = overview.hypotheses.find((c) => c.hypothesis.status === 'active' || c.hypothesis.status === 'draft') ?? overview.hypotheses[0];
    if (first) setSelected(first.hypothesis.id);
  }, [overview, selected, setSelected]);

  async function run(work: () => Promise<HypothesisView>, done?: string): Promise<boolean> {
    setBusy(true);
    try {
      const v = await work();
      setView(v);
      setSelected(v.hypothesis.id);
      loadOverview();
      if (done) toast.success(done);
      return true;
    } catch (e) {
      toast.error(errorMessage(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  const save = (d: HypothesisDraft) =>
    selected === NEW
      ? run(() => api.ledgerCreate(d), 'Draft created; seal it before simulating').then((ok) => ok && setTab('plan'))
      : view && run(() => api.ledgerUpdate(view.hypothesis.id, d), 'Plan saved');

  async function act(action: Action, rationale: string, trialIds: string[]) {
    if (!view) return false;
    const id = view.hypothesis.id;
    if (action === 'seal') return run(() => api.ledgerSeal(id, rationale || 'Sealed before simulating.'), 'Sealed: the plan is now the record');
    if (action === 'unseal') return run(() => api.ledgerUnseal(id, rationale), 'Recorded: trials from now on are marked');
    const status = STATUS_OF[action];
    return status ? run(() => api.ledgerDecide(id, status, rationale, trialIds), 'Decision recorded') : false;
  }

  async function remove() {
    if (!view) return;
    setBusy(true);
    try {
      await api.ledgerDelete(view.hypothesis.id);
      setSelected(null);
      setView(null);
      loadOverview();
      toast.success('Draft deleted');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const h = view?.hypothesis;
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader title="Research" subtitle="Hypotheses written before simulating, every try counted, held-out periods sealed, decisions with reasons"
        actions={<div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={() => setDestination(destination ? null : { id: 'compare' })}>{destination ? 'Research ledger' : 'Experiment Compare'}</Button>
          <Button size="sm" variant="outline" onClick={() => setWebOpen(true)}>Web research</Button>
          {communityAccess ? <Button size="sm" variant="outline" onClick={() => setCommunityOpen(true)}>Community drafts</Button> : null}
        </div>} />
      <Drawer open={webOpen} title="Web research" onClose={() => setWebOpen(false)}>
        <WebResearch source={webSource} />
      </Drawer>
      <Drawer open={communityOpen && communityAccess} title="Community drafts" onClose={() => setCommunityOpen(false)}>
        {communityOpen && communityAccess ? <CommunityNotes research={view} /> : null}
      </Drawer>
      {destination?.id === 'compare' ? <div className="min-h-0 flex-1 overflow-auto"><ExperimentEvidence key={destination.alphaId ?? 'compare'} original={destination.alphaId} /></div> : <>
      <ScreenGuide id="research" steps={['Start a hypothesis with one measurable change and how you’ll judge it', 'Save and seal the plan before running tests. Choose dates you haven’t used for tuning.', 'Open Trials to review results or file existing runs. Record what worked and why in the decision log.']} />
      <details className="shrink-0 rounded border border-border px-3 py-1.5 text-xs">
        <summary className="cursor-pointer font-semibold">How to use the ledger</summary>
        <p className="pt-1 text-md">Start a new hypothesis and record the baseline, your intended change and a pass criterion. Seal it before simulating. Existing simulations can be filed from Unfiled. Open Experiment Compare to test a selected variant on the same dates before recording your decision.</p>
      </details>
      <div className="grid min-h-0 flex-1 gap-4 xl:grid-cols-[18rem_minmax(0,1fr)] 2xl:grid-cols-[22rem_minmax(0,1fr)]">
        <Card className="flex min-h-0 flex-col p-4">
          {overview ? (
            <HypothesisList
              cards={overview.hypotheses}
              unfiled={overview.unfiled}
              selected={selected}
              onSelect={setSelected}
              onNew={() => setSelected(NEW)}
              onScratch={() => run(() => api.ledgerScratch(), 'Scratch hypothesis started; write the idea down when it becomes one')}
              busy={busy}
            />
          ) : (
            <Skeleton className="h-64" />
          )}
        </Card>

        <div className="flex min-h-0 min-w-0 flex-col gap-4">
          {selected === UNFILED ? (
            <Card className="min-h-0 flex-1 overflow-y-auto p-5">
              <h2 className="font-display text-2xl font-bold uppercase tracking-wide text-hi">Unfiled trials</h2>
              <p className="mt-1 text-xs text-lo">Simulations that ran without a hypothesis</p>
              <div className="mt-4">
                <Unfiled
                  cards={overview?.hypotheses ?? []}
                  onFiled={(id) => {
                    loadOverview();
                    setSelected(id);
                    setTab('trials');
                  }}
                />
              </div>
            </Card>
          ) : null}

          {selected === NEW ? (
            <Card className="min-h-0 flex-1 overflow-y-auto p-5">
              <h2 className="font-display text-2xl font-bold uppercase tracking-wide text-hi">New hypothesis</h2>
              <p className="mt-1 text-xs text-lo">Write what you believe and how you will judge it, before the first simulation</p>
              <div className="mt-4">
                <PlanForm hypothesis={null} onSave={save} saving={busy} />
              </div>
            </Card>
          ) : null}

          {isHypothesis && !view ? <Skeleton className="h-64" /> : null}

          {view && h ? (
            <Card className="flex min-h-0 flex-1 flex-col p-5">
              <div className="grid shrink-0 gap-3">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0">
                    <h2 className="break-words font-display text-2xl font-bold uppercase tracking-wide text-hi">{h.title}</h2>
                    {h.idea ? <p className="mt-1 max-w-3xl text-sm text-md">{h.idea}</p> : null}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    <Badge variant={STATUS_TONE[h.status]}>{h.status}</Badge>
                    {h.sealedAt ? (
                      <Badge variant="accent" title={`Sealed ${fmtTime(h.sealedAt)}`}>
                        <Lock className="mr-1 inline h-3 w-3" aria-hidden="true" />
                        sealed
                      </Badge>
                    ) : (
                      <Badge variant="neutral">not sealed</Badge>
                    )}
                    {h.unsealedAt ? (
                      <Badge variant="gold" title={`Held-out period looked at ${fmtTime(h.unsealedAt)}`}>
                        <Eye className="mr-1 inline h-3 w-3" aria-hidden="true" />
                        held-out seen
                      </Badge>
                    ) : null}
                    {view.overBudget ? <Badge variant="danger">over budget</Badge> : null}
                  </div>
                </div>
                <BudgetBar used={view.counts.total} budget={h.budgetSims} className="max-w-md" />
                {!h.sealedAt && view.counts.total ? (
                  <p className="text-xs text-gold-ink">{view.counts.total} trial(s) ran before sealing. They count; seal the plan before going further so the rest are judged against it.</p>
                ) : null}
                <Decide view={view} busy={busy} onAct={act} onDelete={remove} />
              </div>

              <Tabs<Tab>
                className="mt-3 shrink-0"
                value={tab}
                onChange={setTab}
                label="Hypothesis"
                tabs={[
                  { value: 'plan', label: 'Plan', icon: FileText },
                  { value: 'trials', label: 'Trials', icon: ClipboardList, badge: <Badge variant="neutral">{view.trials.length}</Badge> },
                  { value: 'integrity', label: 'Integrity', icon: Activity },
                  { value: 'log', label: 'Log', icon: ScrollText, badge: view.decisions.length + view.notes.length ? <Badge variant="neutral">{view.decisions.length + view.notes.length}</Badge> : undefined },
                ]}
              />
              <div className="mt-4 min-h-0 flex-1 overflow-y-auto pr-1">
                {tab === 'plan' ? h.sealedAt ? <PlanRecord h={h} /> : <PlanForm hypothesis={h} onSave={save} saving={busy} /> : null}
                {tab === 'trials' ? <TrialsTable trials={view.trials} best={view.integrity?.bestTrial ?? null} /> : null}
                {tab === 'integrity' ? <IntegrityCard view={view} /> : null}
                {tab === 'log' ? <Log view={view} busy={busy} onNote={(body) => run(() => api.ledgerNote(h.id, body), 'Note added')} /> : null}
              </div>
            </Card>
          ) : null}

          {!selected && overview && overview.hypotheses.length === 0 ? (
            <EmptyState
              title="Start with an idea"
              body="A hypothesis says what you believe, why, and what result would make you drop it, before the first simulation. Then every try is counted against it, and the deflated Sharpe tells you how much of the best result is luck."
              actionLabel="New hypothesis"
              onAction={() => setSelected(NEW)}
            />
          ) : null}
        </div>
      </div></>}
    </div>
  );
}
