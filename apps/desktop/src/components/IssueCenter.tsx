import { useEffect, useState } from 'react';
import { Button, Card } from '@pitwall/ui';
import { CircleAlert, Copy } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { api, inTauri, type QueueOverview, type AiCallRow } from '../ipc';
import { Drawer } from './Drawer';
import { issuesRead, useIssues, useUnreadIssues } from '../lib/issues';

type Resources = { memoryAvailable: number | null; memoryTotal: number | null; diskAvailable: number | null };
const gib = (bytes: number | null | undefined) => bytes == null ? 'unavailable' : `${(bytes / 2 ** 30).toFixed(1)} GiB`;

function SystemHealth() {
  const [queue, setQueue] = useState<QueueOverview>();
  const [activity, setActivity] = useState<AiCallRow[]>();
  const [resources, setResources] = useState<Resources>();
  const [revision, refresh] = useState(0);
  useEffect(() => {
    let live = true;
    void api.queueOverview(true).then((result) => { if (live) setQueue(result); }).catch(() => undefined);
    void api.aiLog(20).then((result) => { if (live) setActivity(result); }).catch(() => undefined);
    if (inTauri) void invoke<Resources>('system_resources').then((result) => { if (live) setResources(result); }).catch(() => undefined);
    return () => { live = false; };
  }, [revision]);
  const limited = queue?.api.reduce((sum, row) => sum + row.rateLimited, 0);
  return <Card flat className="mb-2 grid gap-2 p-3 text-xs">
    <div className="flex items-center justify-between gap-2"><h3 className="text-sm font-semibold">System Health</h3><Button size="sm" variant="outline" onClick={() => refresh((r) => r + 1)}>Refresh</Button></div>
    <div className="grid gap-1 sm:grid-cols-2">
      <p>Queue · {queue ? `${queue.counts.simsRunning} running · ${queue.counts.simsQueued} waiting · ${queue.counts.simsHeld} held` : 'unavailable'}</p>
      <p>BRAIN · {limited == null ? 'unavailable' : `${limited} rate limits in the last hour`}</p>
      <p>AI providers · {activity ? `${activity.filter((call) => !call.ok).length} failed of ${activity.length} recent calls` : 'unavailable'}</p>
      <p>Runner · {queue?.runner.message ?? 'unavailable'}</p>
      <p>Available memory · {gib(resources?.memoryAvailable)} / {gib(resources?.memoryTotal)}</p>
      <p>Pitwall volume free · {gib(resources?.diskAvailable)}</p>
    </div>
  </Card>;
}

export function ProblemButton() {
  const unread = useUnreadIssues();
  return <button type="button" aria-label={unread ? `Problems, ${unread} unread` : 'Problems'} title="Problems"
    className={`ah-focus-ring relative grid h-8 w-10 shrink-0 place-items-center text-white/75 hover:bg-white/10 hover:text-white ${unread ? 'z-50 bg-chrome' : ''}`}
    onClick={() => window.dispatchEvent(new Event('pw:problems'))}>
    <CircleAlert className="h-4 w-4" />
    {unread ? <span className="absolute right-0.5 top-0 rounded bg-danger-solid px-0.5 text-[9px] text-white">{Math.min(unread, 99)}</span> : null}
  </button>;
}

export function IssueCenter({ floating = false }: { floating?: boolean }) {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);
  const issues = useIssues();
  useEffect(() => {
    const show = () => { setOpen(true); issuesRead(); };
    window.addEventListener('pw:problems', show);
    return () => window.removeEventListener('pw:problems', show);
  }, []);
  useEffect(() => { if (open) issuesRead(); }, [open, issues]);
  return <>
    {floating ? <div className="fixed right-2 top-2 z-30"><ProblemButton /></div> : null}
    <Drawer open={open} title="Problems" subtitle="Errors from this Pitwall window" onClose={() => setOpen(false)}>
      {open ? <SystemHealth /> : null}
      {issues.length ? <div className="grid min-w-0 gap-2">{issues.map((issue) =>
        <Card key={issue.id} flat className="grid min-w-0 gap-1.5 p-3">
          <div className="flex min-w-0 flex-wrap items-start justify-between gap-2">
            <h3 className="min-w-0 break-words text-sm font-semibold">{issue.title}</h3>
            <Button variant="ghost" size="sm" onClick={() => {
              void navigator.clipboard.writeText(`${issue.id}\n${issue.detail}`).then(() => setCopied(issue.id)).catch(() => undefined);
            }}><Copy className="h-3.5 w-3.5" /> {copied === issue.id ? 'Copied' : 'Copy details'}</Button>
          </div>
          <p className="font-data text-xs text-lo">{issue.id} · {new Date(issue.at).toLocaleTimeString()}{issue.count > 1 ? ` · ${issue.count} occurrences` : ''}</p>
          {issue.detail !== issue.title ? <details className="min-w-0 text-xs">
            <summary className="cursor-pointer text-accent-ink">Technical details</summary>
            <pre className="mt-1 whitespace-pre-wrap [overflow-wrap:anywhere] text-md">{issue.detail}</pre>
          </details> : null}
        </Card>
      )}</div> : <p className="text-sm text-md">No errors recorded.</p>}
    </Drawer>
  </>;
}
