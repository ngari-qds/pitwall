import { forwardRef, type AnchorHTMLAttributes, type ButtonHTMLAttributes, type ComponentType, type ElementType, type HTMLAttributes, type ReactNode } from 'react';
import { cn } from '../lib/cn';

/** Renders as <a> by default; pass `as={Link}` (React Router, Next.js) and that component's props. */
interface LinkLikeProps {
  as?: ElementType;
  active?: boolean;
  className?: string;
  children: ReactNode;
  href?: string;
  to?: string;
  [prop: string]: unknown;
}

type IconType = ComponentType<{ className?: string }>;

/** Text tabs with a 2px underline; the row sits on a hairline. Controlled. */
export function Tabs<T extends string>({ tabs, value, onChange, className, label = 'Sections' }: { tabs: { value: T; label: ReactNode; icon?: IconType; badge?: ReactNode }[]; value: T; onChange: (value: T) => void; className?: string; label?: string }) {
  return (
    <div className={cn('ah pw-tabs flex min-w-0 flex-wrap gap-x-4 border-b border-border xl:gap-x-5', className)} role="tablist" aria-label={label}>
      {tabs.map(({ value: key, label: text, icon: Icon, badge }) => (
        <button
          key={key}
          type="button"
          role="tab"
          aria-selected={value === key}
          onClick={() => onChange(key)}
          className={cn(
            'ah-focus-ring -mb-px flex shrink-0 items-center gap-2 border-b-2 py-3 font-body text-xs font-semibold uppercase tracking-widest transition-colors',
            value === key ? 'border-accent text-accent-ink' : 'border-transparent text-md hover:border-accent hover:text-accent',
          )}
        >
          {Icon ? <Icon className="h-4 w-4" /> : null}
          {text}
          {badge}
        </button>
      ))}
    </div>
  );
}

/** White sidebar column with a right hairline (dashboard navigation). */
export function SideNav({ title, subtitle, className, children, ...props }: HTMLAttributes<HTMLElement> & { title?: ReactNode; subtitle?: ReactNode }) {
  return (
    <aside className={cn('ah w-60 shrink-0 border-r border-border bg-s1', className)} {...props}>
      {title ? (
        <div className="border-b border-border p-5">
          <div className="font-display text-sm font-bold uppercase tracking-widest text-hi">{title}</div>
          {subtitle ? <div className="mt-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{subtitle}</div> : null}
        </div>
      ) : null}
      <nav className="p-3">{children}</nav>
    </aside>
  );
}

/**
 * Sidebar item. Active = 2px accent left edge, 10% accent fill, accent text.
 * Pass `as={Link}` (React Router, Next.js) plus its props to use your router.
 */
export const SideNavItem = forwardRef<HTMLElement, LinkLikeProps & { icon?: IconType }>(
  ({ as = 'a', active = false, icon, className, children, ...props }, ref) => {
    const Tag = as as ElementType;
    const Icon = icon as IconType | undefined;
    return (
    <Tag
      ref={ref}
      aria-current={active ? 'page' : undefined}
      className={cn(
        'ah ah-focus-ring mb-1 flex items-center gap-3 px-4 py-3 font-body text-xs font-semibold uppercase tracking-widest',
        active ? 'border-l-2 border-accent bg-accent/10 text-accent-ink' : 'text-md hover:bg-s2 hover:text-hi',
        className as string | undefined,
      )}
      {...props}
    >
      {Icon ? <Icon className="h-4 w-4" aria-hidden="true" /> : null}
      {children}
    </Tag>
    );
  },
);
SideNavItem.displayName = 'SideNavItem';

/** Near-black fixed header bar (64px desktop, 56px mobile) with blurred backdrop. */
/** `navClassName` adjusts the link row; by default it shows from the `lg` breakpoint, as on a website with a menu button. */
export function TopBar({ brand, actions, fixed = true, className, navClassName, children }: { brand?: ReactNode; actions?: ReactNode; fixed?: boolean; className?: string; navClassName?: string; children?: ReactNode }) {
  return (
    <header
      className={cn(
        'ah z-50 h-14 border-b border-white/10 bg-chrome text-white shadow-[0_1px_0_rgba(255,255,255,0.05),0_18px_42px_rgba(0,0,0,0.28)] backdrop-blur-2xl md:h-16',
        fixed ? 'fixed inset-x-0 top-0' : 'relative',
        className,
      )}
    >
      <div className="mx-auto flex h-full max-w-[1760px] items-center justify-between gap-6 px-5 sm:px-8 lg:px-10">
        <div className="flex items-center gap-3">{brand}</div>
        <nav className={cn('hidden items-center gap-8 lg:flex', navClassName)}>{children}</nav>
        <div className="flex items-center gap-1">{actions}</div>
      </div>
    </header>
  );
}

/** White header link; a 1px accent underline grows from the centre on hover and when active. */
export const TopNavLink = forwardRef<HTMLElement, LinkLikeProps>(({ as = 'a', active = false, className, children, ...props }, ref) => {
  const Tag = as as ElementType;
  return (
  <Tag
    ref={ref}
    aria-current={active ? 'page' : undefined}
    className={cn(
      'ah ah-focus-ring relative flex h-14 items-center font-body text-sm font-semibold tracking-tight text-white drop-shadow-[0_1px_8px_rgba(0,0,0,0.35)] transition-colors md:h-16',
      'after:absolute after:bottom-3 after:left-0 after:h-px after:w-full after:origin-center after:bg-accent after:transition-transform after:duration-300 after:ease-out hover:after:scale-x-100 focus-visible:after:scale-x-100',
      active ? 'after:scale-x-100' : 'after:scale-x-0',
      className as string | undefined,
    )}
    {...props}
  >
    {children}
  </Tag>
  );
});
TopNavLink.displayName = 'TopNavLink';

/** Translucent square control for use over photos, maps and media viewers. */
export const OverlayButton = forwardRef<HTMLButtonElement, ButtonHTMLAttributes<HTMLButtonElement> & { active?: boolean }>(({ className, active = false, type = 'button', ...props }, ref) => (
  <button
    ref={ref}
    type={type}
    className={cn(
      'ah ah-focus-ring flex h-9 min-w-9 items-center justify-center gap-1 rounded-sm border px-2 font-body text-[10px] font-semibold uppercase tracking-widest backdrop-blur-sm transition disabled:opacity-45',
      active ? 'border-accent bg-accent-solid text-inv' : 'border-white/20 bg-black/60 text-white/80 hover:border-accent hover:text-accent',
      className,
    )}
    {...props}
  />
));
OverlayButton.displayName = 'OverlayButton';

/** Monospace caption chip on 70% black, e.g. "3/8 photos" over an image. */
export function OverlayLabel({ className, ...props }: HTMLAttributes<HTMLSpanElement>) {
  return <span className={cn('ah bg-black/70 px-3 py-1 font-data text-xs text-white', className)} {...props} />;
}

/** Plain text link in the accent colour (uppercase tracked, like "View all"). */
export const TextLink = forwardRef<HTMLAnchorElement, AnchorHTMLAttributes<HTMLAnchorElement>>(({ className, ...props }, ref) => (
  <a ref={ref} className={cn('ah ah-focus-ring font-body text-xs font-semibold uppercase tracking-widest text-accent-ink hover:text-hi', className)} {...props} />
));
TextLink.displayName = 'TextLink';
