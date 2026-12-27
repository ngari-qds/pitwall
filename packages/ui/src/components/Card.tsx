import { forwardRef, type HTMLAttributes } from 'react';
import { cn } from '../lib/cn';

export interface CardProps extends HTMLAttributes<HTMLDivElement> {
  /** Hover glow: accent for interactive cards, fire for call-to-action cards, gold border for featured. */
  glow?: 'none' | 'accent' | 'fire' | 'gold';
  /** Flat bordered panel (no shadow), as used for forms and side panels. */
  flat?: boolean;
  padded?: boolean;
}

export const Card = forwardRef<HTMLDivElement, CardProps>(({ glow = 'none', flat = false, padded = true, className, ...props }, ref) => (
  <div
    ref={ref}
    className={cn(
      'ah pw-card min-w-0 bg-s1',
      flat ? 'border border-border' : 'rounded shadow-card',
      padded && 'p-5',
      glow === 'accent' && 'hover:shadow-accent',
      glow === 'fire' && 'hover:shadow-fire',
      glow === 'gold' && 'border border-gold/25',
      className,
    )}
    {...props}
  />
));
Card.displayName = 'Card';

/** Tinted information panel ("Financing available"). */
export function Callout({ title, tone = 'accent', className, children, ...props }: HTMLAttributes<HTMLDivElement> & { title?: string; tone?: 'accent' | 'fire' | 'gold' | 'success' | 'danger' }) {
  const tones = {
    accent: 'border-accent/20 bg-accent/10 text-accent-ink',
    fire: 'border-fire/20 bg-fire/10 text-fire-ink',
    gold: 'border-gold/25 bg-gold/10 text-gold-ink',
    success: 'border-success/25 bg-success/10 text-success-ink',
    danger: 'border-danger/30 bg-danger/10 text-danger-ink',
  };
  return (
    <div className={cn('ah border p-4', tones[tone], className)} {...props}>
      {title ? <p className="font-body text-xs font-semibold uppercase tracking-widest">{title}</p> : null}
      <div className={cn('text-sm leading-relaxed text-md', title && 'mt-2')}>{children}</div>
    </div>
  );
}

/** Caption on top, large monospace value underneath. */
export function StatTile({ label, value, tone = 'hi', hint, className }: { label: string; value: React.ReactNode; tone?: 'hi' | 'accent' | 'fire' | 'success' | 'danger'; hint?: React.ReactNode; className?: string }) {
  const tones = { hi: 'text-hi', accent: 'text-accent-ink', fire: 'text-fire-ink', success: 'text-success-ink', danger: 'text-danger-ink' };
  return (
    <div className={cn('ah pw-stat min-w-0 rounded bg-s1 p-4 shadow-card', className)}>
      <p className="font-body text-xs font-semibold uppercase tracking-widest text-lo">{label}</p>
      <p className={cn('mt-2 font-data text-2xl', tones[tone])}>{value}</p>
      {hint ? <p className="mt-1 text-xs text-lo">{hint}</p> : null}
    </div>
  );
}
