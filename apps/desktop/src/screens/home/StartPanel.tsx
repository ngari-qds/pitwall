import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Card, cn } from '@pitwall/ui';
import { Check, Circle, Loader2, Play, Rocket } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type AiOverview, type AutopilotStatus, type DataOverview, type SyncJob } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { openSettings } from '../../lib/intent';
import type { Screen } from '../../components/AppBar';
import { DEFAULT_CHARTER } from '../mission/AutopilotPanel';
import { useScreenActive } from '../../lib/screenActive';

type State = 'ok' | 'running' | 'missing' | 'optional';

interface Check {
  key: string;
  title: string;
  detail: string;
  state: State;
  fix?: { label: string; run: () => void };
}

const ACTIVE = ['queued', 'running', 'waiting'];

/**
 * Start: what Pitwall needs before it researches on its own, each with its state and a fix, and
 * one button that gets everything going. It queues the syncs still missing (they run in the
 * background and resume after a restart) and starts an autopilot as soon as the data is in. The
 * autopilot simulates only within its charter's budgets, and nothing is ever submitted for you.
 */
export function StartPanel({ onNavigate }: { onNavigate: (s: Screen) => void }) {
  const screenActive = useScreenActive();
  const [data, setData] = useState<DataOverview | null>(null);
  const [ai, setAi] = useState<AiOverview | null>(null);
  const [pilots, setPilots] = useState<AutopilotStatus[] | null>(null);
  const [armed, setArmed] = useRemembered('home.autostart', false);
  // The regions to research in (empty: every region the account may use).
  const [regions, setRegions] = useRemembered<string[]>('home.regions', []);
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    api.dataOverview().then(setData).catch(() => setData(null));
    api.autopilots(false).then(setPilots).catch(() => setPilots([]));
  }, []);
  useEffect(() => {
    load();
    api.aiOverview().then(setAi).catch(() => setAi(null));
  }, [load]);
  const jobs = (data?.jobs ?? []).filter((j) => ACTIVE.includes(j.state));
  const running = (pilots ?? []).find((p) => p.autopilot.status === 'running');
  useEffect(() => {
    if (!screenActive) return;
    if (!jobs.length && !armed && !running) return;
    const id = setInterval(load, 4000);
    return () => clearInterval(id);
  }, [jobs.length, armed, running, load, screenActive]);

  const busyWith = (kind: string) => jobs.some((j) => JSON.stringify(j.params ?? '').includes(`"job":"${kind}"`) || j.title.toLowerCase().includes(kind));
  const queue = async (job: SyncJob) => {
    if (busyWith(job.job)) return;
    await api.syncQueue(job);
  };
  const access = !!data?.accessFetchedAt;
  const offered = [...new Set((data?.access ?? []).map((a) => a.region))].sort();
  const chosen = regions.filter((r) => offered.includes(r));
  const inChosen = (region: string) => !chosen.length || chosen.includes(region);
  const withFields = (data?.scopes ?? []).filter((s) => s.fields > 0 && inChosen(s.scope.region)).length;
  // The catalog of the chosen regions only (every scope when none is chosen).
  const catalogScopes = chosen.length
    ? (data?.access ?? []).filter((a) => chosen.includes(a.region)).flatMap((a) => a.universes.map((universe) => ({ instrumentType: a.instrumentType, region: a.region, delay: a.delay, universe })))
    : [];
  const catalog = withFields > 0;
  const alphas = !!data?.alphasSyncedUntil;
  // The crew string names who answers; "rules" means no provider is usable yet.
  const aiReady = !!ai && !ai.crew.toLowerCase().startsWith('rule');
  const ready = access && catalog && alphas;

  const startPilot = useCallback(async () => {
    const saved = await api.autopilotSave(null, 'Autopilot', { ...DEFAULT_CHARTER, useAi: aiReady, regions: chosen });
    await api.autopilotAction(saved.autopilot.id, 'start');
    toast.success('The autopilot is running: it plans missions, simulates within its budgets and shortlists for your review');
    load();
  }, [aiReady, chosen, load]);

  // Armed: start as soon as the data is in, even after a restart.
  useEffect(() => {
    if (!armed || !ready || running || busy) return;
    setArmed(false);
    setBusy(true);
    startPilot()
      .catch((e) => toast.error(errorMessage(e)))
      .finally(() => setBusy(false));
  }, [armed, ready, running, busy, startPilot, setArmed]);

  async function start() {
    setBusy(true);
    try {
      if (!access) await queue({ job: 'access' });
      // Catalog and alphas need access first; their jobs wait for it in the queue.
      if (!catalog) await queue({ job: 'catalog', scopes: catalogScopes, fields: true, mode: { kind: 'missing' }, datasets: [] });
      if (!alphas) await queue({ job: 'alphas', full: false, scope: {}, set: 'submitted' });
      if (ready) await startPilot();
      else {
        setArmed(true);
        toast.success('Syncing what is missing; the autopilot starts by itself when the data is in');
      }
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const state = (ok: boolean, kind: string): State => (ok ? 'ok' : busyWith(kind) ? 'running' : 'missing');
  const checks: Check[] = [
    {
      key: 'access',
      title: 'What this account may use',
      detail: access ? `${data?.access.length ?? 0} region/delay combinations` : 'regions, universes and settings from BRAIN',
      state: state(access, 'access'),
      fix: { label: 'Sync', run: () => void queue({ job: 'access' }).then(load) },
    },
    {
      key: 'catalog',
      title: 'Data catalog with fields',
      detail: catalog ? `${withFields} of ${(data?.scopes ?? []).filter((x) => inChosen(x.scope.region)).length} scopes${chosen.length ? ` in ${chosen.join(', ')}` : ''} have fields` : `datasets and fields to build alphas from${chosen.length ? ` in ${chosen.join(', ')}` : ''}`,
      state: state(catalog, 'catalog'),
      fix: { label: 'Sync', run: () => void queue({ job: 'catalog', scopes: catalogScopes, fields: true, mode: { kind: 'missing' }, datasets: [] }).then(load) },
    },
    {
      key: 'alphas',
      title: 'Your submitted alphas',
      detail: alphas ? `${data?.alphas ?? 0} mirrored · ${data?.pnl.withSeries ?? 0} with daily PnL` : 'for honest trial counts, correlation and the pyramids',
      state: state(alphas, 'alphas'),
      fix: { label: 'Fetch', run: () => void queue({ job: 'alphas', full: false, scope: {}, set: 'submitted' }).then(load) },
    },
    {
      key: 'ai',
      title: 'An AI provider (optional)',
      detail: aiReady ? `the crew uses ${ai?.crew ?? 'your provider'}` : 'without one, the rules plan and review; add OpenRouter or any provider for the crew',
      state: aiReady ? 'ok' : 'optional',
      fix: aiReady ? undefined : { label: 'Add', run: () => openSettings('ai') },
    },
  ];

  const icon = (s: State) =>
    s === 'ok' ? <Check className="h-4 w-4 text-success-ink" aria-hidden="true" /> : s === 'running' ? <Loader2 className="h-4 w-4 animate-spin text-accent-ink" aria-hidden="true" /> : <Circle className={cn('h-4 w-4', s === 'optional' ? 'text-lo' : 'text-gold-ink')} aria-hidden="true" />;

  return (
    <Card className="flex min-h-0 min-w-0 flex-col p-4">
      <div className="mb-2 flex shrink-0 items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="font-display text-xl font-bold uppercase leading-none text-hi">Start here</h3>
          <p className="mt-1 truncate text-[11px] text-lo">Get the data in, then let the autopilot research within its budgets</p>
        </div>
        {running ? (
          <Badge variant="success">autopilot running</Badge>
        ) : armed ? (
          <Badge variant="accent">starts when the data is in</Badge>
        ) : null}
      </div>
      {offered.length > 1 ? (
        <div className="mb-2 grid shrink-0 gap-1">
          <span className="text-[11px] text-lo">Research in {chosen.length ? `${chosen.length} of ${offered.length} regions` : 'every region this account may use'}: its catalog is fetched and the autopilot keeps to them.</span>
          <div className="flex flex-wrap gap-1" role="group" aria-label="Regions to research in">
            {offered.map((r) => {
              const on = chosen.includes(r);
              return (
                <button
                  key={r}
                  type="button"
                  aria-pressed={on}
                  onClick={() => setRegions(on ? chosen.filter((x) => x !== r) : [...chosen, r])}
                  className={cn('ah-focus-ring border px-1.5 py-0.5 font-data text-[11px]', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
                >
                  {r}
                </button>
              );
            })}
          </div>
        </div>
      ) : null}
      <ol className="grid min-h-0 flex-1 content-start gap-1 overflow-y-auto">
        {checks.map((c, i) => (
          <li key={c.key} className="flex min-w-0 items-center gap-2 border border-border px-2.5 py-1.5">
            <span className="w-3 shrink-0 font-data text-[11px] text-lo">{i + 1}</span>
            {icon(c.state)}
            <span className="grid min-w-0 flex-1">
              <span className="truncate text-sm text-hi">{c.title}</span>
              <span className="truncate text-[11px] text-lo">{c.state === 'running' ? 'syncing now…' : c.detail}</span>
            </span>
            {c.state === 'missing' || c.state === 'optional' ? (
              c.fix ? (
                <Button size="sm" variant="ghost" onClick={c.fix.run}>
                  {c.fix.label}
                </Button>
              ) : null
            ) : null}
          </li>
        ))}
        {running ? (
          <li className="px-1 pt-1 text-[11px] text-md">
            {running.missions.length} mission(s) · {running.simsUsed} sims · {running.shortlisted} shortlisted so far
          </li>
        ) : null}
      </ol>
      <div className="mt-2 grid shrink-0 gap-1.5">
        {running ? (
          <Button variant="outline" onClick={() => onNavigate('missions')}>
            <Rocket className="h-4 w-4" aria-hidden="true" /> Watch it in Mission Control
          </Button>
        ) : (
          <Button variant="fire" loading={busy} onClick={start} disabled={armed && !ready}>
            <Play className="h-4 w-4" aria-hidden="true" /> {ready ? 'Start the autopilot' : armed ? 'Waiting for the data…' : 'Start: sync, then research'}
          </Button>
        )}
        <span className="line-clamp-2 text-[11px] leading-snug text-lo" title={`${DEFAULT_CHARTER.maxSims} simulations at most, ${DEFAULT_CHARTER.simsPerDay} a day, ${DEFAULT_CHARTER.maxMissions} missions; it stops at ${DEFAULT_CHARTER.targetShortlisted} shortlisted.`}>
          Within its charter ({DEFAULT_CHARTER.maxSims} sims at most, {DEFAULT_CHARTER.simsPerDay} a day); change it in Mission Control → Autopilot. Nothing is submitted for you.
        </span>
      </div>
    </Card>
  );
}
