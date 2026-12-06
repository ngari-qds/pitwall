import type { HTMLAttributes, ReactNode } from 'react';
import { AlertTriangle, Inbox } from 'lucide-react';
import { cn } from '../lib/cn';
import { Button } from './Button';

export function Skeleton({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn('ah ah-skeleton', className)} aria-hidden="true" {...props} />;
}
export const SkeletonBox = ({ className, ...props }: HTMLAttributes<HTMLDivElement>) => <Skeleton className={cn('h-24 w-full', className)} {...props} />;
export const SkeletonText = ({ className, ...props }: HTMLAttributes<HTMLDivElement>) => <Skeleton className={cn('h-3 w-full', className)} {...props} />;
export const SkeletonCircle = ({ className, ...props }: HTMLAttributes<HTMLDivElement>) => <Skeleton className={cn('rounded-full', className)} {...props} />;

export function EmptyState({ title, body, icon, actionLabel, onAction, className }: { title: string; body?: ReactNode; icon?: ReactNode; actionLabel?: string; onAction?: () => void; className?: string }) {
  return (
    <div className={cn('ah flex min-h-[240px] flex-col items-center justify-center border border-border bg-s1 p-6 text-center', className)}>
      <span className="mb-4 text-accent-ink [&>svg]:h-12 [&>svg]:w-12">{icon ?? <Inbox aria-hidden="true" />}</span>
      <h2 className="font-display text-3xl font-bold uppercase tracking-wide text-hi">{title}</h2>
      {body ? <p className="mt-2 max-w-md text-sm leading-relaxed text-md">{body}</p> : null}
      {actionLabel ? (
        <Button className="mt-6" variant="accent" onClick={onAction}>
          {actionLabel}
        </Button>
      ) : null}
    </div>
  );
}

export function ErrorState({ title = 'Something went wrong', body, onRetry, className }: { title?: string; body?: ReactNode; onRetry?: () => void; className?: string }) {
  return (
    <div className={cn('ah border border-danger/30 bg-danger/10 p-6 text-danger-ink', className)} role="alert">
      <div className="flex items-center gap-3">
        <AlertTriangle className="h-5 w-5" aria-hidden="true" />
        <h2 className="font-display text-xl font-bold uppercase tracking-wide">{title}</h2>
      </div>
      {body ? <p className="mt-2 text-sm text-md">{body}</p> : null}
      {onRetry ? (
        <Button className="mt-4" variant="danger" onClick={onRetry}>
          Retry
        </Button>
      ) : null}
    </div>
  );
}

/** Thin progress bar (uploads, completion). value is 0-100. */
export function Progress({ value, label, className }: { value: number; label?: string; className?: string }) {
  const clamped = Math.max(0, Math.min(100, value));
  return (
    <div className={cn('ah', className)}>
      {label ? (
        <div className="mb-2 flex justify-between font-body text-xs font-semibold uppercase tracking-widest text-md">
          <span>{label}</span>
          <span className="font-data">{Math.round(clamped)}%</span>
        </div>
      ) : null}
      <div className="h-1 bg-s2" role="progressbar" aria-valuenow={clamped} aria-valuemin={0} aria-valuemax={100}>
        <div className="h-full bg-accent transition-all" style={{ width: `${clamped}%` }} />
      </div>
    </div>
  );
}

/** Options for react-hot-toast's <Toaster toastOptions={toastOptions} /> matching the site. */
export const toastOptions = {
  style: { background: 'var(--c-surface-1)', color: 'var(--c-text-hi)', border: '1px solid var(--c-border-hi)', borderRadius: 'var(--radius-sm)', fontFamily: 'var(--font-body)' },
};
