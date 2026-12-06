import type { ReactNode } from 'react';
import { Button, cn } from '@pitwall/ui';
import type { LucideIcon } from 'lucide-react';
import type { SyncJob, Task } from '../../ipc';
import { fmtAgo } from '../../lib/format';
import { latestTask } from '../../lib/jobs';

/** What the last task recorded for a job says, in a few words. */
export function jobStatus(t: Task | undefined): { text: string; tone: string; dot: string } | null {
  if (!t) return null;
  const pct = t.progress.total ? Math.round((t.progress.done / t.progress.total) * 100) : null;
  switch (t.state) {
    case 'running':
      return { text: `running${pct != null ? ` · ${pct}%` : ''}${t.progress.message ? ` · ${t.progress.message}` : ''}`, tone: 'text-accent-ink', dot: 'bg-accent animate-pulse' };
    case 'queued':
      return { text: 'queued', tone: 'text-gold-ink', dot: 'bg-gold' };
    case 'waiting':
      return { text: t.waitReason === 'signIn' ? 'waits for sign-in' : t.waitReason === 'rateLimit' ? 'paced by BRAIN; resumes by itself' : 'waiting', tone: 'text-gold-ink', dot: 'bg-gold' };
    case 'paused':
      return { text: 'paused; click to see it', tone: 'text-gold-ink', dot: 'bg-gold' };
    case 'done':
      return { text: `done ${fmtAgo(t.finishedAt ?? t.updatedAt)}`, tone: 'text-lo', dot: 'bg-success' };
    case 'failed':
      return { text: `failed${t.lastError ? `: ${t.lastError}` : ''}`, tone: 'text-danger-ink', dot: 'bg-danger' };
    case 'cancelled':
      return { text: 'cancelled', tone: 'text-lo', dot: 'bg-border-hi' };
    default:
      return null;
  }
}

/**
 * A button for one sync job that knows its recorded task: it shows what the task last did, and a
 * click on a job that is already queued or running shows that task instead of queuing a twin.
 */
export function JobButton({
  job,
  tasks,
  onRun,
  icon: Icon,
  children,
  hint,
  variant = 'outline',
  compact = false,
  disabled,
}: {
  job: SyncJob;
  tasks: Task[];
  onRun: (job: SyncJob) => void;
  icon: LucideIcon;
  children: ReactNode;
  hint?: string;
  variant?: 'accent' | 'outline' | 'ghost' | 'fire';
  compact?: boolean;
  disabled?: boolean;
}) {
  const st = jobStatus(latestTask(tasks, job));
  if (compact) {
    return (
      <Button size="sm" variant="ghost" disabled={disabled} onClick={() => onRun(job)} title={[hint, st?.text].filter(Boolean).join(' — ')} className="relative">
        <Icon className="h-3.5 w-3.5" aria-hidden="true" /> {children}
        {st ? <span className={cn('absolute right-1 top-1 h-1.5 w-1.5', st.dot)} aria-label={st.text} /> : null}
      </Button>
    );
  }
  return (
    <div className="grid min-w-0 content-start gap-1">
      {/* The label wraps inside its column instead of running into the next one. */}
      <Button variant={variant} disabled={disabled} onClick={() => onRun(job)} title={hint} className="h-auto min-w-0 justify-start whitespace-normal py-2 text-left leading-tight">
        <Icon className="h-4 w-4 shrink-0" aria-hidden="true" /> <span className="min-w-0">{children}</span>
      </Button>
      <p className={cn('min-h-4 truncate text-[11px]', st?.tone ?? 'text-lo')} title={st?.text ?? hint}>
        {st ? (
          <>
            <span className={cn('mr-1.5 inline-block h-1.5 w-1.5 align-middle', st.dot)} aria-hidden="true" />
            {st.text}
          </>
        ) : (
          (hint ?? 'never run')
        )}
      </p>
    </div>
  );
}
