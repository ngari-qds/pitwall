import type { HTMLAttributes } from 'react';
import { cva, type VariantProps } from 'class-variance-authority';
import { cn } from '../lib/cn';

export const badgeVariants = cva('ah inline-flex items-center gap-1 rounded-sm border px-2 py-0.5 font-body text-[10px] font-semibold uppercase tracking-widest', {
  variants: {
    variant: {
      accent: 'border-accent/30 bg-accent/10 text-accent-ink',
      fire: 'border-fire/30 bg-fire/10 text-fire-ink',
      gold: 'border-gold/30 bg-gold/10 text-gold-ink',
      success: 'border-success/30 bg-success/10 text-success-ink',
      danger: 'border-danger/30 bg-danger/10 text-danger-ink',
      neutral: 'border-border bg-s2 text-md',
    },
  },
  defaultVariants: { variant: 'neutral' },
});

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement>, VariantProps<typeof badgeVariants> {}

/** Status chip: colour at 10% fill, 30% border, full-strength text. */
export function Badge({ className, variant, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ variant }), className)} {...props} />;
}
