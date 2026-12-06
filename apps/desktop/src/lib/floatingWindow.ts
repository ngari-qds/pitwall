/**
 * Floating panel windows: pop a panel (the Queue, for one) into its own OS window so it stays in
 * view while you work in another bench. Each floating window loads the same app with `?pwwindow=<id>`
 * and renders just that panel (see FloatingView). Labels are `pw-<id>`, which the window capability
 * (`pw-*`) grants Pitwall's commands. A no-op in the browser preview.
 */
import { inTauri } from '../ipc';

/** The panel id this window was opened to show, or null for the main window / the browser preview. */
export function floatingWindowId(): string | null {
  try {
    return new URLSearchParams(window.location.search).get('pwwindow');
  } catch {
    return null;
  }
}

/** Opens (or focuses) a floating window showing the panel `id`. */
export async function popOut(id: string, title: string): Promise<void> {
  if (!inTauri) return;
  const { WebviewWindow } = await import('@tauri-apps/api/webviewWindow');
  const label = `pw-${id}`;
  const existing = await WebviewWindow.getByLabel(label);
  if (existing) {
    await existing.setFocus().catch(() => {});
    return;
  }
  const w = new WebviewWindow(label, {
    url: `index.html?pwwindow=${encodeURIComponent(id)}`,
    title: `Pitwall · ${title}`,
    width: 960,
    height: 740,
    minWidth: 480,
    minHeight: 360,
    center: true,
  });
  // Surface a creation failure instead of failing silently.
  w.once('tauri://error', (e) => console.error('could not open the floating window', e));
}
