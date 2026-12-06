import { useEffect, useState } from 'react';
import { Button } from '@pitwall/ui';
import { Maximize2 } from 'lucide-react';
import { inTauri } from '../ipc';

/** The share of the screen's width and height the window must cover to count as "the whole screen". */
const SHARE = 0.85;

/**
 * Whether the window has the screen to itself: maximized, full screen, or (a tiling desktop such as
 * Hyprland, where a window filling its workspace is not "maximized") covering nearly all of the
 * screen. When the screen cannot be measured, the window counts as fitting: never lock by mistake.
 */
async function fits(): Promise<boolean> {
  try {
    if (inTauri) {
      const { getCurrentWindow, currentMonitor } = await import('@tauri-apps/api/window');
      const w = getCurrentWindow();
      const [maximized, fullscreen, monitor, size] = await Promise.all([w.isMaximized(), w.isFullscreen(), currentMonitor(), w.outerSize()]);
      if (maximized || fullscreen || !monitor) return true;
      const area = monitor.workArea?.size ?? monitor.size;
      return size.width >= area.width * SHARE && size.height >= area.height * SHARE;
    }
    const width = window.screen?.availWidth || window.outerWidth;
    const height = window.screen?.availHeight || window.outerHeight;
    return window.outerWidth >= width * SHARE && window.outerHeight >= height * SHARE;
  } catch {
    return true;
  }
}

/** Re-measured on every resize (debounced); `true` until the first measurement. */
export function useWindowFits(): boolean {
  const [ok, setOk] = useState(true);
  useEffect(() => {
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const check = () => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        fits().then((v) => alive && setOk(v));
      }, 150);
    };
    check();
    window.addEventListener('resize', check);
    return () => {
      alive = false;
      clearTimeout(timer);
      window.removeEventListener('resize', check);
    };
  }, []);
  return ok;
}

/**
 * Pitwall is laid out for the whole screen, with nothing scrolling the page. In a smaller window
 * the app is covered and cannot be used until the window is maximized (work in progress keeps
 * running in the background).
 */
export function WindowGuard() {
  const ok = useWindowFits();
  // While covered, keys reach nothing behind (shortcuts, fields); F11 still makes it full screen.
  useEffect(() => {
    if (ok) return;
    const swallow = (e: KeyboardEvent) => {
      if (e.key === 'F11' || (e.target instanceof Element && e.target.closest('[aria-labelledby=pw-window-title]'))) return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener('keydown', swallow, true);
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    return () => window.removeEventListener('keydown', swallow, true);
  }, [ok]);
  if (ok) return null;
  async function maximize() {
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().maximize();
    } catch {
      // The desktop decides; the note below says what to do by hand.
    }
  }
  return (
    <div className="fixed inset-0 z-[100] flex items-center justify-center bg-base/95 p-6 backdrop-blur-sm" role="alertdialog" aria-modal="true" aria-labelledby="pw-window-title">
      <div className="grid max-w-md gap-3 border border-border bg-s1 p-6 text-center shadow-card">
        <Maximize2 className="mx-auto h-8 w-8 text-accent-ink" aria-hidden="true" />
        <h2 id="pw-window-title" className="font-display text-2xl font-bold uppercase leading-none text-hi">
          Maximize Pitwall
        </h2>
        <p className="text-sm text-md">Pitwall is laid out for the whole screen so nothing needs scrolling. It is paused for input until the window is maximized; simulations, syncs and agents keep running.</p>
        {inTauri ? (
          <Button variant="accent" className="mx-auto" onClick={maximize}>
            <Maximize2 className="h-4 w-4" aria-hidden="true" /> Maximize
          </Button>
        ) : null}
        <p className="text-[11px] text-lo">On a tiling desktop (Hyprland, Sway, i3), give Pitwall a workspace of its own or make it full screen.</p>
      </div>
    </div>
  );
}
