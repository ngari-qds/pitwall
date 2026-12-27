import { CircleHelp, Coffee, Gauge, Minus, Palette, PanelLeftClose, PanelLeftOpen, Search, Square, X } from 'lucide-react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, errorMessage, inTauri } from '../ipc';
import toast from 'react-hot-toast';
import { THEMES, applyTheme, loadTheme, type ThemeChoice } from '../lib/theme';
import { useEffect, useState } from 'react';
import { useConcurrency } from './Concurrency';
import { openSettings } from '../lib/intent';

function SlotCounter() {
  const { c } = useConcurrency();
  return <button type="button" className="ah-focus-ring flex h-full shrink-0 items-center gap-1.5 border-l border-white/10 px-2 text-xs text-white/80 hover:bg-white/10"
    title="BRAIN simulation slots in use. Open simulation limits." onClick={() => openSettings('simulation')}>
    <Gauge className={`h-3.5 w-3.5 ${c && c.effective < c.limit ? 'text-gold' : 'text-accent'}`} aria-hidden="true" />
    <span>BRAIN slots</span><span className="font-data">{c ? `${c.inFlight}/${c.effective}` : '—'}</span>
  </button>;
}

export function WindowBar({ collapsed, onToggle }: { collapsed: boolean; onToggle?: () => void }) {
  const [theme, setTheme] = useState(loadTheme);
  const [appearance, setAppearance] = useState(false);
  const [awake, setAwake] = useState<boolean | null>(null);
  const [savingAwake, setSavingAwake] = useState(false);
  const ready = Boolean(onToggle);
  useEffect(() => {
    if (!ready || !inTauri) return;
    let current = true;
    api.keepAwakeGet().then((on) => { if (current) setAwake(on); }, () => undefined);
    const update = (event: Event) => setAwake((event as CustomEvent<boolean>).detail);
    window.addEventListener('pw:keep-awake', update);
    return () => { current = false; window.removeEventListener('pw:keep-awake', update); };
  }, [ready]);
  async function toggleAwake() {
    setSavingAwake(true);
    try {
      const on = await api.keepAwakeSet(!awake);
      window.dispatchEvent(new CustomEvent('pw:keep-awake', { detail: on }));
    } catch (err) { toast.error(errorMessage(err)); }
    finally { setSavingAwake(false); }
  }
  useEffect(() => {
    const read = () => setTheme(loadTheme());
    window.addEventListener('pw:theme', read);
    return () => window.removeEventListener('pw:theme', read);
  }, []);
  const native = inTauri ? getCurrentWindow() : null;
  const Icon = collapsed ? PanelLeftOpen : PanelLeftClose;
  const run = (action: () => Promise<unknown>) => { void action().catch(() => undefined); };
  const button = 'ah-focus-ring grid h-8 w-10 shrink-0 place-items-center text-white/75 hover:bg-white/10 hover:text-white';
  return <header className="flex h-8 shrink-0 items-center border-b border-white/10 bg-chrome">
    {onToggle ? <button type="button" className={button} onClick={onToggle} aria-label={collapsed ? 'Expand sidebar' : 'Collapse sidebar'}><Icon className="h-4 w-4" /></button> : null}
    {onToggle ? <button type="button" className={button} title="Search commands (Ctrl+K)" aria-label="Search commands" onClick={() => window.dispatchEvent(new Event('pw:command-palette'))}><Search className="h-4 w-4" /></button> : null}
    {onToggle ? <button type="button" className={button} title="Open Pitwall roadmap" aria-label="Open Pitwall roadmap" onClick={() => window.dispatchEvent(new Event('pw:roadmap'))}><CircleHelp className="h-4 w-4" /></button> : null}
    {onToggle ? <div className="relative" onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget)) setAppearance(false); }}>
      <button type="button" title="Change theme" aria-label="Change theme" aria-expanded={appearance} className={button}
        onClick={() => setAppearance((open) => !open)}><Palette className="h-4 w-4" /></button>
      {appearance ? <div className="absolute left-0 top-full z-50 grid min-w-40 gap-1 border border-border bg-s1 p-2 shadow-card">
        <label className="text-xs font-semibold text-md" htmlFor="window-theme">Theme</label>
        <select id="window-theme" className="min-w-0 border border-border bg-s1 p-1.5 text-sm text-hi"
          value={theme} onChange={(e) => { applyTheme(e.target.value as ThemeChoice); setAppearance(false); }}>
          {THEMES.map(({ id, label }) => <option key={id} value={id}>{label}</option>)}
        </select>
      </div> : null}
    </div> : null}
    {onToggle && awake !== null ? <button type="button" title="Keep this computer awake" aria-label="Keep this computer awake" aria-pressed={awake}
      disabled={savingAwake} className={`${button} ${awake ? 'bg-white/10 text-accent' : ''}`} onClick={() => void toggleAwake()}><Coffee className="h-4 w-4" /></button> : null}
    <div className="h-full flex-1" data-tauri-drag-region />
    {onToggle ? <SlotCounter /> : null}
    {native ? <>
      <button type="button" className={button} aria-label="Minimize window" onClick={() => run(() => native.minimize())}><Minus className="h-4 w-4" /></button>
      <button type="button" className={button} aria-label="Maximize or restore window" onClick={() => run(() => native.toggleMaximize())}><Square className="h-3.5 w-3.5" /></button>
      <button type="button" className={`${button} hover:bg-danger-solid`} aria-label="Close window" onClick={() => run(() => native.close())}><X className="h-4 w-4" /></button>
    </> : null}
  </header>;
}
