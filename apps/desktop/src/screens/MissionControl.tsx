import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Card, EmptyState, PageHeader, Progress, Tabs } from '@pitwall/ui';
import { Activity, Archive, BookOpen, Bot, Grid3x3, ListChecks, MessagesSquare, Plane, Rocket, TrendingUp } from 'lucide-react';
import toast from '../lib/toast';
import { api, errorMessage, type MissionAction, type MissionCard, type MissionDetail, type MissionPlan, type ResearchOverview } from '../ipc';
import { fmtInt } from '../lib/format';
import { useRemembered } from '../lib/useRemembered';
import { openSettings, take } from '../lib/intent';
import { Brief } from './mission/Brief';
import { QuotaPlanner } from './mission/QuotaPlanner';
import { CampaignDrawer, DossierDialog } from './mission/CampaignDrawer';
import { AutopilotPanel } from './mission/AutopilotPanel';
import { AgentsPanel } from './mission/AgentsPanel';
import { CrewRoomPanel } from './mission/CrewRoom';
import { CoveragePanel } from './mission/CoveragePanel';
import { LearningPanel } from './mission/LearningPanel';
import { MissionView } from './mission/MissionView';
import { KnowledgePanel, ReviewQueue } from './mission/Panels';
import { PlanEditor } from './mission/PlanEditor';
import { StatusBadge, fmtTime } from './mission/shared';
import { ScreenGuide } from '../components/ScreenGuide';
import { useScreenActive } from '../lib/screenActive';

type Tab = 'missions' | 'coverage' | 'learned' | 'autopilot' | 'agents' | 'review' | 'room' | 'knowledge';
// What you run and where to aim it, what waits for you, then what the crew did and learned. AI
// settings live in Settings.
const TABS: Tab[] = ['missions', 'coverage', 'learned', 'autopilot', 'agents', 'review', 'room', 'knowledge'];

/** Tell Pitwall what you want (or let it recommend), review the plan, press Start. */
export function MissionControl() {
  const screenActive = useScreenActive();
  const [stored, setTab] = useRemembered<Tab>('missions.tab', 'missions');
  const tab: Tab = TABS.includes(stored) ? stored : 'missions';
  useEffect(() => {
    const go = (e: Event) => {
      const t = (e as CustomEvent<string>).detail as Tab;
      if (TABS.includes(t)) setTab(t);
    };
    window.addEventListener('pw:missions-tab', go);
    return () => window.removeEventListener('pw:missions-tab', go);
  }, [setTab]);
  const [overview, setOverview] = useState<ResearchOverview | null>(null);
  const [selected, setSelected] = useState<string | null>(() => take('missions.open'));
  useEffect(() => {
    const open = () => { const id = take<string>('missions.open'); if (id) setSelected(id); };
    window.addEventListener('pw:missions-open', open);
    return () => window.removeEventListener('pw:missions-open', open);
  }, []);
  const [detail, setDetail] = useState<MissionDetail | null>(null);
  const [busy, setBusy] = useState(false);
  const [campaign, setCampaign] = useState<string | null>(null);
  const [dossier, setDossier] = useState<string | null>(null);
  const [showTrash, setShowTrash] = useState(false);
  const missionRef = useRef<HTMLElement>(null);
  const actionRevision = useRef(0);
  const actionPending = useRef(false);

  const refresh = useCallback(() => {
    if (actionPending.current) return;
    const revision = actionRevision.current;
    return api
      .researchOverview()
      .then((next) => {
        if (revision === actionRevision.current) setOverview(next);
      })
      .catch((e) => {
        if (revision === actionRevision.current) toast.error(errorMessage(e));
      });
  }, []);

  useEffect(() => {
    if (!screenActive) return;
    refresh();
    const t = setInterval(refresh, 2500);
    return () => clearInterval(t);
  }, [refresh, screenActive]);

  // The selected mission refreshes while it runs.
  useEffect(() => {
    if (!screenActive) return;
    if (!selected) {
      setDetail(null);
      return;
    }
    let alive = true;
    const load = () => {
      if (actionPending.current) return;
      const revision = actionRevision.current;
      api
        .missionDetail(selected)
        .then((d) => {
          if (alive && revision === actionRevision.current) setDetail(d.mission.deletedAt ? null : d);
        })
        .catch((e) => {
          if (alive && revision === actionRevision.current) {
            toast.error(errorMessage(e));
            setSelected(null);
          }
        });
    };
    load();
    const t = setInterval(load, 2500);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [selected, screenActive]);

  // Open the newest mission when nothing is selected.
  useEffect(() => {
    if (!selected && overview?.missions.length) setSelected(overview.missions[0].id);
  }, [overview, selected]);

  async function step<T>(p: Promise<T>, ok?: string): Promise<T | undefined> {
    setBusy(true);
    try {
      const r = await p;
      if (ok) toast.success(ok);
      refresh();
      return r;
    } catch (e) {
      toast.error(errorMessage(e));
      return undefined;
    } finally {
      setBusy(false);
    }
  }

  async function plan(intent: string) {
    const d = await step(api.missionPlan(intent), intent.trim() ? 'Plan ready: review it, then Start' : 'Recommendation ready: review it, then Start');
    if (d) {
      setDetail(d);
      setSelected(d.mission.id);
      // Bring the plan into view: it is what you review next.
      requestAnimationFrame(() => missionRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
    }
  }

  async function start(p: MissionPlan, dirty: boolean) {
    if (!detail) return;
    if (dirty) {
      const saved = await step(api.missionSavePlan(detail.mission.id, p));
      if (!saved) return;
    }
    const d = await step(api.missionStart(detail.mission.id), 'Started: the campaigns run as resumable tasks');
    if (d) setDetail(d);
  }

  async function missionAction(id: string, a: MissionAction) {
    if (busy || actionPending.current) return;
    actionPending.current = true;
    actionRevision.current += 1;
    setBusy(true);
    const messages = { pause: 'Paused', resume: 'Resumed', stop: 'Stopped', delete: 'Moved to Trash', purge: 'Deleted permanently', restore: 'Restored' };
    try {
      await api.missionAction(id, a);
      toast.success(messages[a]);
      if (a === 'delete') {
        setOverview((previous) => {
          const removed = previous?.missions.find((mission) => mission.id === id);
          return previous && {
            ...previous,
            missions: previous.missions.filter((mission) => mission.id !== id),
            trash: removed ? [removed, ...previous.trash] : previous.trash,
          };
        });
        setShowTrash(true);
        setSelected((current) => current === id ? null : current);
        setDetail((current) => current?.mission.id === id ? null : current);
        setCampaign(null);
      } else if (a === 'purge' || a === 'restore') {
        setOverview((previous) => previous && { ...previous, trash: previous.trash.filter((mission) => mission.id !== id) });
      } else if (selected === id) {
        setDetail(await api.missionDetail(id));
      }
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      actionPending.current = false;
      refresh();
      setBusy(false);
    }
  }

  const crew = overview?.crew ?? 'rules';
  const usingAi = !crew.startsWith('rules');
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader
        title="Mission Control"
        subtitle="Say what you want, or let Pitwall recommend. Review the plan. Press Start."
        actions={
          <div className="flex flex-wrap items-center gap-3">
            <button type="button" className="ah-focus-ring" onClick={() => openSettings('ai')} title={`${crew} · set up in Settings → AI & crew`}>
              <Badge variant={usingAi ? 'success' : 'neutral'}>{usingAi ? 'AI crew' : 'rule crew'}</Badge>
            </button>
            <span className="flex items-center gap-2 text-xs text-md" title={overview?.runner.message}>
              <Activity className={`h-4 w-4 ${overview?.runner.running ? 'animate-pulse text-accent-ink' : 'text-lo'}`} aria-hidden="true" />
              {overview?.runner.running ? 'running' : (overview?.runner.message ?? '…')}
            </span>
          </div>
        }
      />

      <ScreenGuide id="missions" needs={['access', 'catalog']} steps={['Say what you want, or press Recommend (or let the Autopilot plan for you)', 'Review the plan: scope, data, sweep, gates', 'Start it; results land in Review and the Queue']} />
      <Tabs
        label="Mission Control"
        className="shrink-0"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'missions', label: 'Missions', icon: Rocket },
          { value: 'coverage', label: 'Coverage', icon: Grid3x3 },
          { value: 'learned', label: 'What worked', icon: TrendingUp },
          { value: 'autopilot', label: 'Autopilot', icon: Plane },
          { value: 'agents', label: 'Research agents', icon: Bot },
          { value: 'review', label: 'Review', icon: ListChecks, badge: overview?.review ? <Badge variant="accent">{overview.review}</Badge> : undefined },
          { value: 'room', label: 'Crew room', icon: MessagesSquare },
          { value: 'knowledge', label: 'Lessons & archetypes', icon: BookOpen },
        ]}
      />

      <div className="min-h-0 flex-1">
      {tab === 'coverage' ? (
        <CoveragePanel
          onPlan={(intent) => {
            setTab('missions');
            void plan(intent);
          }}
        />
      ) : null}
      {tab === 'missions' ? (
          <div className="grid h-full min-h-0 gap-4 xl:grid-cols-[20rem_minmax(0,1fr)]">
            <aside className="flex min-h-0 flex-col gap-3" aria-label="Missions">
              <Brief crew={crew} busy={busy} onPlan={plan} onStarted={(d) => { setDetail(d); setSelected(d.mission.id); refresh(); }} />
              <QuotaPlanner onPlanned={(d) => { setDetail(d); setSelected(d.mission.id); refresh(); }} />
              <div className="grid min-h-24 flex-1 content-start gap-2 overflow-y-auto pr-1">
              {(overview?.missions ?? []).map((m) => (
                <MissionTile key={m.id} m={m} active={m.id === selected} onClick={() => { if (!busy) setSelected(m.id); }} />
              ))}
              {overview && overview.missions.length === 0 ? <p className="text-sm text-lo">No missions yet. Describe one, or press Recommend.</p> : null}
              {overview?.trash.length ? (
                <Button size="sm" variant="ghost" onClick={() => setShowTrash(!showTrash)}>
                  <Archive className="h-4 w-4" aria-hidden="true" /> Trash ({overview.trash.length})
                </Button>
              ) : null}
              {showTrash
                ? overview?.trash.map((m) => (
                    <Card key={m.id} className="p-3" flat>
                      <p className="truncate text-sm text-md">{m.title}</p>
                      <div className="mt-2 flex gap-1">
                        <Button size="sm" variant="ghost" disabled={busy} onClick={() => missionAction(m.id, 'restore')}>Restore</Button>
                        <Button size="sm" variant="danger" disabled={busy} onClick={() => missionAction(m.id, 'purge')}>Delete permanently</Button>
                      </div>
                    </Card>
                  ))
                : null}
              </div>
            </aside>
            <section ref={missionRef} className="min-h-0 overflow-y-auto pr-1" aria-label="Selected mission">
              {detail?.mission.id === selected ? (
                detail.mission.status === 'draft' ? (
                  <PlanEditor
                    detail={detail}
                    busy={busy}
                    onSave={async (p) => {
                      const d = await step(api.missionSavePlan(detail.mission.id, p), 'Plan saved');
                      if (d) setDetail(d);
                    }}
                    onStart={start}
                    onDiscard={() => missionAction(detail.mission.id, 'delete')}
                  />
                ) : (
                  <MissionView
                    detail={detail}
                    busy={busy}
                    onAction={(a) => missionAction(detail.mission.id, a)}
                    onCampaignAction={(id, a) => step(api.campaignAction(id, a))}
                    onOpenCampaign={setCampaign}
                    onNote={async (text) => {
                      await step(api.journalNote(detail.mission.id, null, text));
                    }}
                    onEditNote={async (id, text) => {
                      await step(api.journalEdit(id, text));
                    }}
                    onDeleteNote={async (id) => {
                      await step(api.journalDelete(id));
                    }}
                    onDecide={async (id, approve) => {
                      await step(api.proposalDecide(id, approve, ''), approve ? 'Approved: it runs within the campaign budget' : 'Rejected');
                    }}
                  />
                )
              ) : (
                <EmptyState title="Plan a mission" body="Pitwall turns what you ask for into campaigns with a structure mix (single field, single dataset, cross-dataset), budgets and gates. You can edit everything before starting." />
              )}
            </section>
          </div>
      ) : null}
      {tab === 'autopilot' ? (
        <div className="h-full overflow-y-auto pr-1">
          <AutopilotPanel
            onOpenMission={(id) => {
              setSelected(id);
              setTab('missions');
            }}
          />
        </div>
      ) : null}
      {tab === 'agents' ? <div className="h-full overflow-y-auto pr-1"><AgentsPanel /></div> : null}
      {tab === 'review' ? <div className="h-full overflow-y-auto pr-1"><ReviewQueue onDossier={setDossier} /></div> : null}
      {tab === 'room' ? <CrewRoomPanel /> : null}
      {tab === 'learned' ? <LearningPanel /> : null}
      {tab === 'knowledge' ? <div className="h-full overflow-y-auto pr-1"><KnowledgePanel /></div> : null}
      </div>

      {campaign ? <CampaignDrawer id={campaign} onClose={() => setCampaign(null)} onDossier={setDossier} /> : null}
      {dossier ? <DossierDialog id={dossier} onClose={() => setDossier(null)} /> : null}
    </div>
  );
}

function MissionTile({ m, active, onClick }: { m: MissionCard; active: boolean; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className={`border p-4 text-left transition-colors ${active ? 'border-accent bg-s1' : 'border-border hover:border-border-hi'}`}>
      <div className="flex items-center justify-between gap-2">
        <StatusBadge status={m.status} />
        <span className="font-data text-[11px] text-lo">{fmtTime(m.createdAt)}</span>
      </div>
      <p className="mt-2 line-clamp-2 text-sm text-hi">{m.title || 'Mission'}</p>
      <p className="mt-1 text-[11px] text-lo">{m.campaigns} campaign(s) · {m.mode === 'recommended' ? 'recommended' : 'asked'}</p>
      {m.status !== 'draft' ? (
        <>
          <Progress className="mt-3" value={m.simsBudget ? (m.simsUsed / m.simsBudget) * 100 : 0} />
          <p className="mt-1 text-[11px] text-md">{fmtInt(m.simsUsed)} / {fmtInt(m.simsBudget)} sims · {fmtInt(m.shortlisted)} shortlisted</p>
        </>
      ) : null}
    </button>
  );
}
