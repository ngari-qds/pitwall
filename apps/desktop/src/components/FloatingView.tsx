import type { ReactNode } from 'react';
import { Button } from '@pitwall/ui';
import { ExternalLink } from 'lucide-react';
import { Queue } from '../screens/Queue';
import { popOut, floatingWindowId } from '../lib/floatingWindow';
import { inTauri } from '../ipc';

/** The panels that can live in their own floating window. Add a row to make another poppable. */
const PANELS: Record<string, { title: string; render: () => ReactNode }> = {
  queue: { title: 'Queue', render: () => <Queue /> },
};

/** Whether `id` names a poppable panel. */
export function canFloat(id: string): id is keyof typeof PANELS {
  return id in PANELS;
}

/**
 * The whole contents of a floating window: just one panel, framed. The backend session is shared
 * across windows, so the panel's data works here; it needs an active session (the main window signs
 * in). ScreenActive defaults to true, so the panel polls.
 */
export function FloatingView({ id, active }: { id: string; active: boolean }) {
  const panel = PANELS[id];
  if (!panel) {
    return <div className="grid h-screen place-items-center bg-base p-6 text-center text-sm text-lo">This window has nothing to show.</div>;
  }
  if (!active) {
    return (
      <div className="grid h-screen place-items-center bg-base p-6 text-center text-sm text-lo">
        Sign in to Pitwall&apos;s main window — then this window shows the {panel.title}.
      </div>
    );
  }
  return (
    <div className="flex h-screen flex-col bg-base">
      <header className="shrink-0 border-b border-border px-4 py-2 font-display text-sm font-bold uppercase tracking-wide text-hi">{panel.title}</header>
      <main className="min-h-0 flex-1 overflow-y-auto p-3">{panel.render()}</main>
    </div>
  );
}

/**
 * A small "pop out" button that opens a panel in its own window. Hidden in the browser preview and
 * inside a floating window (it is already popped).
 */
export function PopOutButton({ id, title, className }: { id: string; title: string; className?: string }) {
  if (!inTauri || floatingWindowId()) return null;
  return (
    <Button size="sm" variant="ghost" className={className} onClick={() => popOut(id, title)} title={`Open the ${title} in its own window`} aria-label={`Pop ${title} out into its own window`}>
      <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" /> Pop out
    </Button>
  );
}
