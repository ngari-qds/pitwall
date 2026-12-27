import { createContext, useContext, type HTMLAttributes, type ReactNode } from 'react';
import { cn } from '../lib/cn';

/** The 40 x 1px accent line that sits above every section heading. */
export function AccentRule({ className }: { className?: string }) {
  return <span className={cn('ah ah-accent-rule', className)} aria-hidden="true" />;
}

export function SectionHeading({ title, eyebrow, action, as: Tag = 'h2', className }: { title: ReactNode; eyebrow?: ReactNode; action?: ReactNode; as?: 'h1' | 'h2' | 'h3'; className?: string }) {
  return (
    <div className={cn('ah pw-section-heading flex flex-wrap items-end justify-between gap-3', className)}>
      <div>
        <AccentRule />
        <Tag className="font-display text-4xl font-bold uppercase leading-none tracking-wide text-hi">{title}</Tag>
        {eyebrow ? <p className="mt-2 font-body text-xs uppercase tracking-widest text-lo">{eyebrow}</p> : null}
      </div>
      {action}
    </div>
  );
}

/** What an app shows at the top right of every page header, after the page's own actions (a mini-player, say). */
export const PageHeaderExtra = createContext<ReactNode>(null);

/** Dashboard-style page title with a subtitle and right-aligned actions. */
export function PageHeader({ title, subtitle, actions, className }: { title: ReactNode; subtitle?: ReactNode; actions?: ReactNode; className?: string }) {
  const extra = useContext(PageHeaderExtra);
  return (
    <div className={cn('ah pw-page-header flex min-w-0 shrink-0 flex-col gap-2 md:flex-row md:items-center md:justify-between', className)}>
      <div className="min-w-0 md:flex-1">
        <h1 className="font-display text-3xl font-extrabold uppercase leading-none text-hi">{title}</h1>
        {subtitle ? <p className="mt-1 font-body text-xs leading-snug text-lo">{subtitle}</p> : null}
      </div>
      {actions || extra ? (
        <div className="flex min-w-0 flex-wrap items-center gap-2 md:justify-end">
          {actions}
          {extra}
        </div>
      ) : null}
    </div>
  );
}

export function Eyebrow({ className, ...props }: HTMLAttributes<HTMLParagraphElement>) {
  return <p className={cn('ah font-body text-xs font-semibold uppercase tracking-widest text-lo', className)} {...props} />;
}

/** Monospace figure: prices, counters, IDs, timestamps. */
export function DataText({ size = 'md', tone = 'hi', className, ...props }: HTMLAttributes<HTMLSpanElement> & { size?: 'sm' | 'md' | 'lg'; tone?: 'hi' | 'md' | 'lo' | 'accent' | 'fire' }) {
  const sizes = { sm: 'text-xs', md: 'text-sm', lg: 'text-2xl' };
  const tones = { hi: 'text-hi', md: 'text-md', lo: 'text-lo', accent: 'text-accent-ink', fire: 'text-fire-ink' };
  return <span className={cn('ah font-data', sizes[size], tones[tone], className)} {...props} />;
}

export function Divider({ label, className }: { label?: string; className?: string }) {
  if (!label) return <div className={cn('ah h-px w-full bg-border', className)} role="separator" />;
  return (
    <div className={cn('ah flex items-center gap-3 font-body text-[10px] font-semibold uppercase tracking-widest text-lo', className)} role="separator">
      <div className="h-px flex-1 bg-border" />
      <span>{label}</span>
      <div className="h-px flex-1 bg-border" />
    </div>
  );
}

/** Content width and gutters used across the site (1760px max, 16px / 40px gutters). */
export function Container({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn('ah mx-auto w-full max-w-[1760px] px-4 lg:px-10', className)} {...props} />;
}
