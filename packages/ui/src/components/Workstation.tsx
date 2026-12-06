import type { HTMLAttributes, ReactNode } from 'react';
import { cn } from '../lib/cn';

/** A keyboard key, for shortcut hints. */
export function Kbd({ className, ...props }: HTMLAttributes<HTMLElement>) {
  return (
    <kbd
      className={cn('ah inline-flex min-w-5 items-center justify-center rounded-sm border border-border-hi bg-s2 px-1 font-data text-[10px] text-md', className)}
      {...props}
    />
  );
}

/** A label/value grid for statistics: uppercase labels, monospace right-aligned values. */
export function KeyValue({ items, className }: { items: { label: ReactNode; value: ReactNode; tone?: 'hi' | 'lo' | 'accent' | 'success' | 'danger' | 'gold' }[]; className?: string }) {
  const tones = { hi: 'text-hi', lo: 'text-lo', accent: 'text-accent-ink', success: 'text-success-ink', danger: 'text-danger-ink', gold: 'text-gold-ink' };
  return (
    <dl className={cn('ah grid grid-cols-[auto_1fr] gap-x-6 gap-y-2', className)}>
      {items.map((item, i) => (
        <div key={i} className="contents">
          <dt className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{item.label}</dt>
          <dd className={cn('m-0 text-right font-data text-sm', tones[item.tone ?? 'hi'])}>{item.value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** A value with its change, coloured by direction (for example, Sharpe after a variant). */
export function MetricDelta({ value, delta, digits = 2, better = 'up', className }: { value: number; delta?: number; digits?: number; better?: 'up' | 'down'; className?: string }) {
  const good = delta === undefined || delta === 0 ? undefined : (delta > 0) === (better === 'up');
  return (
    <span className={cn('ah inline-flex items-baseline gap-2 font-data', className)}>
      <span className="text-hi">{value.toFixed(digits)}</span>
      {delta !== undefined ? (
        <span className={cn('text-xs', good === undefined ? 'text-lo' : good ? 'text-success-ink' : 'text-danger-ink')}>
          {delta > 0 ? '+' : ''}
          {delta.toFixed(digits)}
        </span>
      ) : null}
    </span>
  );
}
