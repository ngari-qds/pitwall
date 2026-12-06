import { forwardRef, type ButtonHTMLAttributes } from 'react';
import { cva, type VariantProps } from 'class-variance-authority';
import { Loader2 } from 'lucide-react';
import { cn } from '../lib/cn';

export const buttonVariants = cva(
  'ah ah-focus-ring inline-flex min-h-11 items-center justify-center gap-2 whitespace-nowrap rounded-sm px-4 font-body text-sm font-semibold uppercase tracking-widest transition-all duration-200 disabled:pointer-events-none disabled:opacity-45',
  {
    variants: {
      variant: {
        accent: 'bg-accent-solid text-inv hover:bg-accent-press',
        fire: 'bg-fire-solid text-inv hover:bg-fire-press',
        outline: 'border border-border-hi bg-transparent text-hi hover:border-accent hover:text-accent-ink',
        ghost: 'text-md hover:bg-s2 hover:text-hi',
        surface: 'border border-border bg-s1 text-hi hover:border-border-hi hover:bg-s2',
        whatsapp: 'border border-wa/30 bg-wa/10 text-wa hover:bg-wa hover:text-inv',
        danger: 'border border-danger/30 bg-danger/10 text-danger-ink hover:bg-danger-solid hover:text-inv',
      },
      size: {
        sm: 'min-h-9 px-3 text-xs',
        md: 'min-h-11 px-4',
        lg: 'min-h-12 px-6 font-display text-base',
        icon: 'h-11 w-11 min-h-11 p-0',
      },
      full: { true: 'w-full' },
    },
    defaultVariants: { variant: 'surface', size: 'md' },
  },
);

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement>, VariantProps<typeof buttonVariants> {
  /** Shows a spinner and disables the button. */
  loading?: boolean;
}

/** Uppercase, tracked, 2px-radius button. Use one `fire` per screen for the top call to action. */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(({ children, className, disabled, loading = false, variant, size, full, type = 'button', ...props }, ref) => (
  <button ref={ref} type={type} className={cn(buttonVariants({ variant, size, full }), className)} disabled={disabled || loading} aria-busy={loading || undefined} {...props}>
    {loading ? <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" /> : null}
    {children}
  </button>
));
Button.displayName = 'Button';
