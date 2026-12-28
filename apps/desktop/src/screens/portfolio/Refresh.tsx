import { useEffect, useRef, useState } from 'react';
import { Button, NativeSelect } from '@pitwall/ui';
import { Loader2, RefreshCw } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type AccessRow, type SyncJob, type Task } from '../../ipc';
import { latestTask } from '../../lib/jobs';
import { useRemembered } from '../../lib/useRemembered';

const OPEN = ['queued', 'running', 'waiting'];
/** BRAIN's account figures older than this are flagged as old (you fetch them with Refresh). */
const STALE_MS = 6 * 3_600_000;
const ACCOUNT: SyncJob = { job: 'account' };

/**
 * Portfolio's Refresh: fetches again from BRAIN your pyramid counts, streak and submissions, and
 * your submitted alphas (live ones with daily PnL) for every region or one region × delay, then
 * reads Portfolio again. Nothing is fetched until you press it: Portfolio only says when the
 * account figures were never fetched or are older than six hours.
 */
export function PortfolioRefresh({ onDone }: { onDone: () => void }) {
  const [access, setAccess] = useState<AccessRow[]>([]);
  const [target, setTarget] = useRemembered<string>('portfolio.refresh.scope', '');
  // What Refresh fetches: just the pyramid and Genius figures (fast, one call), or those plus your
  // submitted alphas and their PnL.
  const [what, setWhat] = useRemembered<'account' | 'all'>('portfolio.refresh.what', 'all');
  const [ids, setIds] = useState<string[]>([]);
  const [message, setMessage] = useState('');
  const [age, setAge] = useState<'never' | 'old' | null>(null);
  const done = useRef(onDone);
  useEffect(() => {
    done.current = onDone;
  });

  // On first show: what this account may use, fetches already running, and how old the account
  // figures are. Nothing is started for you.
  useEffect(() => {
    let live = true;
    api
      .dataOverview()
      .then((d) => {
        if (!live) return;
        setAccess(d.access);
        const open = d.jobs.filter((t) => t.kind.startsWith('sync.') && OPEN.includes(t.state)).map((t) => t.id);
        if (open.length) setIds(open);
        const last = latestTask(d.jobs, ACCOUNT);
        setAge(!last ? 'never' : last.state === 'done' && Date.now() - (last.finishedAt ?? 0) > STALE_MS ? 'old' : null);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);

  // While the fetches run: their progress, then Portfolio read again.
  useEffect(() => {
    if (!ids.length) return;
    const t = setInterval(() => {
      api
        .dataOverview()
        .then((d) => {
          const mine: Task[] = d.jobs.filter((j) => ids.includes(j.id));
          const open = mine.filter((j) => OPEN.includes(j.state));
          setMessage(open[0] ? open[0].progress.message || open[0].title : '');
          if (open.length) return;
          setIds([]);
          done.current();
          const failed = mine.filter((j) => j.state === 'failed');
          if (failed.length) toast.error(failed.map((j) => `${j.title}: ${j.lastError ?? 'failed'}`).join('\n'));
        })
        .catch(() => undefined);
    }, 2000);
    return () => clearInterval(t);
  }, [ids]);

  // By region (every delay and universe in it at once): fewer, larger fetches that stay well
  // within BRAIN's limits.
  const pairs = [...new Set(access.map((a) => a.region))];
  async function refresh() {
    done.current();
    try {
      const region = target ? target.split('·')[0] : '';
      // Pyramids and Genius are the ACCOUNT fetch; the submitted alphas are a separate, heavier
      // fetch, added only when you ask for everything.
      const jobs: SyncJob[] = [ACCOUNT];
      if (what === 'all') jobs.push({ job: 'alphas', full: false, scope: region ? { region } : {}, set: 'submitted' });
      const queued = await Promise.all(jobs.map((j) => api.syncQueue(j)));
      setIds((x) => [...new Set([...x, ...queued])]);
      setAge(null);
      toast(
        what === 'account'
          ? 'Fetching from BRAIN: pyramid counts, multipliers, streak and Genius level only.'
          : `Fetching from BRAIN: pyramid counts and streak, and submitted alphas in ${region || 'every region'}.`,
      );
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  const busy = ids.length > 0;
  return (
    <div className="flex min-w-0 items-center gap-1.5">
      {busy ? (
        <span className="hidden max-w-56 items-center gap-1 truncate text-[11px] text-lo lg:inline-flex" title={message}>
          <Loader2 className="h-3 w-3 shrink-0 animate-spin" aria-hidden="true" /> {message || 'fetching from BRAIN'}
        </span>
      ) : age ? (
        <span className="hidden text-[11px] text-gold-ink lg:inline" title="Press Refresh to fetch them from BRAIN">
          {age === 'never' ? 'Account figures not fetched yet' : 'Account figures over 6 h old'}
        </span>
      ) : null}
      <NativeSelect aria-label="What to refresh" value={what} onChange={(e) => setWhat(e.target.value as 'account' | 'all')} className="h-9 w-44 py-1 text-xs" title="Pyramids & Genius alone is one quick BRAIN call; the other also re-fetches your submitted alphas and their PnL">
        <option value="account">Pyramids &amp; Genius only</option>
        <option value="all">+ submitted alphas</option>
      </NativeSelect>
      <NativeSelect aria-label="Submitted alphas to fetch" value={target.split('·')[0]} onChange={(e) => setTarget(e.target.value)} disabled={what === 'account'} className="h-9 w-36 py-1 text-xs disabled:opacity-50" title="Which submitted alphas Refresh fetches from BRAIN (when fetching alphas)">
        <option value="">Every region</option>
        {pairs.map((p) => (
          <option key={p} value={p}>
            {p}
          </option>
        ))}
      </NativeSelect>
      <Button size="sm" variant="outline" onClick={refresh} disabled={busy} title={what === 'account' ? 'Fetch only your pyramid counts, multipliers, streak and Genius level from BRAIN, then read Portfolio again' : 'Fetch your pyramid counts, streak and submitted alphas from BRAIN again, then read Portfolio again'}>
        {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />}
        Refresh
      </Button>
    </div>
  );
}
