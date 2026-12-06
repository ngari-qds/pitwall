import { cn } from '@pitwall/ui';
import { BookOpen, Database, FlaskConical, Gauge, Layers, ListOrdered, PanelLeftClose, PanelLeftOpen, PieChart, Rocket, Search, Settings as SettingsIcon, ShieldCheck, Timer, type LucideIcon } from 'lucide-react';
import type { ActiveSession, HomeSummary } from '../ipc';
import { fmtAgo, fmtDuration, fmtInt } from '../lib/format';
import { useNow } from '../lib/useSession';
import { useRemembered } from '../lib/useRemembered';
import { Logo } from './Logo';

export type Screen = 'home' | 'missions' | 'workbench' | 'research' | 'queue' | 'alphas' | 'portfolio' | 'data' | 'settings';

export const SCREENS: { id: Screen; label: string; key: string; icon: LucideIcon; group: string }[] = [
  { id: 'home', label: 'Pit Wall', key: '1', icon: Gauge, group: '' },
  { id: 'missions', label: 'Mission Control', key: '2', icon: Rocket, group: 'Run' },
  { id: 'workbench', label: 'Workbench', key: '3', icon: FlaskConical, group: 'Research' },
  { id: 'research', label: 'Research', key: '4', icon: BookOpen, group: 'Research' },
  { id: 'queue', label: 'Queue', key: '5', icon: ListOrdered, group: 'Research' },
  { id: 'alphas', label: 'Alphas', key: '6', icon: Layers, group: 'Research' },
  { id: 'portfolio', label: 'Portfolio', key: '7', icon: PieChart, group: 'Portfolio' },
  { id: 'data', label: 'Data', key: '8', icon: Database, group: 'Account' },
  { id: 'settings', label: 'Settings', key: '9', icon: SettingsIcon, group: 'Account' },
];

/** Simulations left today. Gold under the reserve, danger at zero. */
export function QuotaMeter({ quota }: { quota: HomeSummary['quota'] | undefined }) {
  const now = useNow(60_000);
  if (!quota) {
    return (
      <div className="flex items-center gap-2 font-body text-[10px] font-semibold uppercase tracking-widest text-white/60" title="BRAIN reports the daily quota on simulation requests; none has been made yet.">
        <span className="font-data text-xs text-white/80">—</span> sims today
      </div>
    );
  }
  // The scale is BRAIN's reported daily limit; until one is reported, only the number is shown.
  const limit = quota.limit ?? null;
  const reserve = quota.reserve ?? null;
  const tone = quota.remaining === 0 ? 'bg-danger' : reserve !== null && quota.remaining < reserve ? 'bg-gold' : 'bg-accent';
  const pct = limit ? Math.min(100, (quota.remaining / limit) * 100) : 100;
  return (
    <div className="flex items-center gap-3" title={`Reported by BRAIN ${fmtAgo(quota.reportedAt, now)}${limit ? ` · daily limit ${fmtInt(limit)}` : ''}${reserve ? ` · ${fmtInt(reserve)} kept for your own work` : ''}`}>
      {limit ? (
        <div className="h-1.5 w-12 bg-white/15 lg:w-20" role="meter" aria-label="Simulations left today" aria-valuenow={quota.remaining} aria-valuemin={0} aria-valuemax={limit}>
          <div className={cn('h-full', tone)} style={{ width: `${pct}%` }} />
        </div>
      ) : null}
      <span className="font-data text-xs text-white">{fmtInt(quota.remaining)}</span>
      <span className="hidden font-body text-[10px] font-semibold uppercase tracking-widest text-white/60 lg:inline">sims left</span>
    </div>
  );
}

/** Time left on the BRAIN token; gold in the last 15 minutes unless it renews itself. */
export function SessionPill({ session }: { session: ActiveSession }) {
  const now = useNow(30_000);
  const left = session.expiresAt - Math.floor(now / 1000);
  const warn = left < 15 * 60 && !session.renewable;
  return (
    <div
      className={cn(
        'flex items-center gap-2 border px-2.5 py-1 font-body text-[10px] font-semibold uppercase tracking-widest',
        warn ? 'border-gold/50 text-gold' : 'border-white/15 text-white/70',
      )}
      title={session.renewable ? 'Renews automatically with the remembered password' : 'Sign in again when this expires'}
    >
      {session.renewable ? <ShieldCheck className="h-3.5 w-3.5 text-success" aria-hidden="true" /> : <Timer className="h-3.5 w-3.5" aria-hidden="true" />}
      <span className="font-data text-xs normal-case tracking-normal text-white">{fmtDuration(left)}</span>
      <span className="hidden lg:inline">{session.userId}</span>
    </div>
  );
}

/**
 * The navigation rail on the left: every screen one click (or Ctrl+number) away, grouped by what
 * you do there, with the quota and the session at its foot. It spends width instead of height, so
 * screens get the full window height; collapsed, it keeps only the icons.
 */
export function AppBar({ screen, onNavigate, onSearch, session, quota, preview }: { screen: Screen; onNavigate: (s: Screen) => void; onSearch: () => void; session: ActiveSession; quota: HomeSummary['quota'] | undefined; preview: boolean }) {
  const [collapsed, setCollapsed] = useRemembered('nav.collapsed', false);
  const groups = [...new Set(SCREENS.map((s) => s.group))];
  return (
    <aside className={cn('ah flex h-full shrink-0 flex-col border-r border-white/10 bg-chrome text-white transition-[width] duration-200', collapsed ? 'w-16' : 'w-56')} aria-label="Pitwall">
      <div className={cn('flex h-14 shrink-0 items-center gap-2 border-b border-white/10', collapsed ? 'justify-center px-2' : 'px-4')}>
        <Logo className="h-6 w-6 shrink-0" />
        {!collapsed ? <span className="font-display text-lg font-extrabold uppercase tracking-wider">Pitwall</span> : null}
        {preview && !collapsed ? <span className="ml-auto border border-gold/50 px-1.5 py-0.5 font-body text-[9px] font-semibold uppercase tracking-widest text-gold">Preview</span> : null}
      </div>
      <div className="px-2 pt-3">
        <button
          type="button"
          onClick={onSearch}
          title="Search and commands · Ctrl+K"
          className={cn('ah-focus-ring flex w-full items-center gap-2 border border-white/15 py-1.5 font-body text-[12px] text-white/60 hover:border-white/30 hover:text-white', collapsed ? 'justify-center px-0' : 'px-2.5')}
        >
          <Search className="h-4 w-4 shrink-0" aria-hidden="true" />
          {!collapsed ? <span className="min-w-0 flex-1 truncate text-left">Search, go, do…</span> : null}
          {!collapsed ? <kbd className="font-data text-[10px] text-white/35">Ctrl K</kbd> : <span className="sr-only">Search and commands</span>}
        </button>
      </div>
      <nav className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-2 py-3 [scrollbar-width:none] [@media(max-height:760px)]:gap-1.5 [@media(max-height:760px)]:py-2">
        {groups.map((g) => (
          <div key={g || 'top'} className="grid gap-0.5">
            {g && !collapsed ? <p className="px-2 pb-1 font-body text-[9px] font-semibold uppercase tracking-[0.2em] text-white/40 [@media(max-height:760px)]:pb-0">{g}</p> : null}
            {SCREENS.filter((s) => s.group === g).map((s) => {
              const active = screen === s.id;
              const Icon = s.icon;
              return (
                <button
                  key={s.id}
                  type="button"
                  onClick={() => onNavigate(s.id)}
                  aria-current={active ? 'page' : undefined}
                  title={`${s.label} · Ctrl+${s.key}`}
                  className={cn(
                    'ah-focus-ring group flex items-center gap-3 border-l-2 py-2 font-body text-[13px] font-semibold transition-colors [@media(max-height:760px)]:py-1.5',
                    collapsed ? 'justify-center px-0' : 'px-2.5',
                    active ? 'border-accent bg-white/10 text-white' : 'border-transparent text-white/65 hover:bg-white/5 hover:text-white',
                  )}
                >
                  <Icon className={cn('h-4 w-4 shrink-0', active ? 'text-accent' : 'text-white/55 group-hover:text-white')} aria-hidden="true" />
                  {!collapsed ? <span className="min-w-0 flex-1 truncate text-left">{s.label}</span> : null}
                  {!collapsed ? <kbd className="font-data text-[10px] text-white/30">{s.key}</kbd> : null}
                </button>
              );
            })}
          </div>
        ))}
      </nav>
      <div className={cn('grid shrink-0 gap-2 border-t border-white/10 py-3 [@media(max-height:760px)]:gap-1.5 [@media(max-height:760px)]:py-2', collapsed ? 'justify-items-center px-1' : 'px-3')}>
        {collapsed ? (
          <span className="font-data text-[11px] text-white" title="Simulations left today">{quota ? fmtInt(quota.remaining) : '—'}</span>
        ) : (
          <QuotaMeter quota={quota} />
        )}
        {!collapsed ? <SessionPill session={session} /> : null}
        <button type="button" onClick={() => setCollapsed(!collapsed)} className="ah-focus-ring flex items-center gap-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest text-white/50 hover:text-white" aria-label={collapsed ? 'Expand the navigation' : 'Collapse the navigation'}>
          {collapsed ? <PanelLeftOpen className="h-4 w-4" aria-hidden="true" /> : <PanelLeftClose className="h-4 w-4" aria-hidden="true" />}
          {!collapsed ? 'Collapse' : null}
        </button>
      </div>
    </aside>
  );
}
