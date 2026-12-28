import { useEffect, useState } from 'react';
import { Button, Card } from '@pitwall/ui';
import { CircleAlert, Copy } from 'lucide-react';
import { Drawer } from './Drawer';
import { issuesRead, useIssues, useUnreadIssues } from '../lib/issues';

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
