import { useEffect, useId, useState, type ReactNode } from 'react';
import { ChevronDown } from 'lucide-react';
import { cn } from '../lib/cn';

/** Open/closed state that survives a restart when `key` is set; storage failures are ignored. */
export function useRemembered(key: string | undefined, initial: boolean): [boolean, (v: boolean) => void] {
  const read = () => {
    if (!key) return initial;
    try {
      const v = window.localStorage.getItem(`pw.panel.${key}`);
      return v === null ? initial : v === '1';
    } catch {
      return initial;
    }
  };
  const [open, setOpen] = useState(read);
  useEffect(() => {
    if (!key) return;
    try {
      window.localStorage.setItem(`pw.panel.${key}`, open ? '1' : '0');
    } catch {
      // Private windows and blocked storage: the panel still works, it just forgets.
    }
  }, [key, open]);
  return [open, setOpen];
}

/**
 * A card that opens when needed. The header always shows the title, an eyebrow, a one-line summary
 * (shown while closed, so a closed panel still says what is inside) and actions; the body appears
 * when open. With `id` the open state is remembered.
 */
export function Panel({
  id,
  title,
  eyebrow,
  summary,
  actions,
  defaultOpen = true,
  open: controlled,
  onOpenChange,
  flat = false,
  className,
  bodyClassName,
  children,
}: {
  id?: string;
  title: ReactNode;
  eyebrow?: ReactNode;
  summary?: ReactNode;
  actions?: ReactNode;
  defaultOpen?: boolean;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  flat?: boolean;
  className?: string;
  bodyClassName?: string;
  children?: ReactNode;
}) {
  const [remembered, setRemembered] = useRemembered(id, defaultOpen);
  const open = controlled ?? remembered;
  const setOpen = (v: boolean) => {
    if (controlled === undefined) setRemembered(v);
    onOpenChange?.(v);
  };
  const bodyId = useId();
  return (
    <section className={cn('ah pw-panel min-w-0 bg-s1', flat ? 'border border-border' : 'rounded shadow-card', className)}>
      <div className="pw-panel-heading flex flex-wrap items-center gap-3 px-5 py-4">
        <button
          type="button"
          className="ah-focus-ring group flex min-w-0 flex-1 items-center gap-3 text-left"
          aria-expanded={open}
          aria-controls={bodyId}
          onClick={() => setOpen(!open)}
        >
          <ChevronDown className={cn('h-4 w-4 shrink-0 text-lo transition-transform duration-200 group-hover:text-accent', !open && '-rotate-90')} aria-hidden="true" />
          <span className="min-w-0">
            <span className="block font-display text-lg font-bold uppercase leading-tight tracking-wide text-hi">{title}</span>
            {eyebrow ? <span className="mt-0.5 block font-body text-[11px] uppercase tracking-widest text-lo">{eyebrow}</span> : null}
          </span>
          {!open && summary ? <span className="ml-auto min-w-0 truncate text-xs text-md">{summary}</span> : null}
        </button>
        {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
      </div>
      {open ? (
        <div id={bodyId} className={cn('pw-panel-body min-w-0 border-t border-border px-5 py-4', bodyClassName)}>
          {children}
        </div>
      ) : null}
    </section>
  );
}
