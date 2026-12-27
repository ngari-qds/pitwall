import { useEffect, type ReactNode } from 'react';
import { Button } from '@pitwall/ui';
import { X } from 'lucide-react';
import { useScreenActive } from '../lib/screenActive';

/**
 * A panel that slides over the right of the screen for detail you set once (settings, the data to
 * use): the screen behind keeps its layout, and the drawer's own content scrolls inside it.
 */
export function Drawer({ open, title, subtitle, onClose, children, footer, wide }: { open: boolean; title: string; subtitle?: string; onClose: () => void; children: ReactNode; footer?: ReactNode; wide?: boolean }) {
  const screenActive = useScreenActive();
  useEffect(() => {
    // A drawer left open on a hidden screen does not take the Escape key.
    if (!open || !screenActive) return;
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [open, onClose, screenActive]);
  if (!open) return null;
  return (
    <div className="fixed inset-0 z-40 flex justify-end bg-black/30" onMouseDown={onClose}>
      <aside
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={`ah ah-step-forward flex h-full max-w-[96vw] min-w-0 flex-col border-l border-border bg-s1 shadow-card ${wide ? 'w-[54rem]' : 'w-[34rem]'}`}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <header className="flex items-start justify-between gap-3 border-b border-border px-4 py-2">
          <div className="min-w-0">
            <h2 className="font-display text-xl font-bold uppercase leading-none text-hi">{title}</h2>
            {subtitle ? <p className="mt-1 text-[11px] text-lo">{subtitle}</p> : null}
          </div>
          <Button size="sm" variant="ghost" onClick={onClose} aria-label="Close">
            <X className="h-4 w-4" aria-hidden="true" />
          </Button>
        </header>
        <div className="min-h-0 min-w-0 flex-1 overflow-y-auto overflow-x-hidden p-3">{children}</div>
        {footer ? <footer className="border-t border-border px-4 py-2">{footer}</footer> : null}
      </aside>
    </div>
  );
}
