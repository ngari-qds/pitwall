import { cn } from '@pitwall/ui';
import { Bell, BookOpen, ChevronUp, Database, FlaskConical, Gauge, Layers, ListOrdered, PieChart, Rocket, Search, Settings as SettingsIcon, ShieldCheck, Timer, UserRound, type LucideIcon } from 'lucide-react';
import type { ActiveSession, HomeSummary } from '../ipc';
import { fmtDuration, fmtInt } from '../lib/format';
import { useNow } from '../lib/useSession';
import { openSettings } from '../lib/intent';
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

/** The remaining share of BRAIN's reported quota. A neutral ring represents an unknown limit. */
function QuotaRing({ quota }: { quota: HomeSummary['quota'] | undefined }) {
  const pct = quota?.limit ? Math.max(0, Math.min(100, (100 * quota.remaining) / quota.limit)) : 0;
  const tone = quota?.remaining === 0 ? 'text-danger' : quota?.reserve != null && quota.remaining < quota.reserve ? 'text-gold' : 'text-accent';
  return <span className={cn('relative grid h-8 w-8 shrink-0 place-items-center', tone)} title={quota ? `${fmtInt(quota.remaining)} simulations left${quota.limit ? ` of ${fmtInt(quota.limit)}` : ''}` : 'Simulation quota has not been reported'}>
    <svg className="absolute inset-0 h-full w-full -rotate-90" viewBox="0 0 36 36" aria-hidden="true">
      <circle cx="18" cy="18" r="15" fill="none" stroke="var(--c-border-hi)" strokeWidth="2" />
      {quota?.limit ? <circle cx="18" cy="18" r="15" pathLength="100" fill="none" stroke="currentColor" strokeLinecap="round" strokeWidth="2.5" strokeDasharray={`${pct} 100`} /> : null}
    </svg>
    <UserRound className="h-3.5 w-3.5 text-md" aria-hidden="true" />
  </span>;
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
        warn ? 'border-gold/50 text-gold' : 'border-border text-md',
      )}
      title={session.renewable ? 'Renews automatically with the remembered password' : 'Sign in again when this expires'}
    >
      {session.renewable ? <ShieldCheck className="h-3.5 w-3.5 text-success" aria-hidden="true" /> : <Timer className="h-3.5 w-3.5" aria-hidden="true" />}
      <span className="font-data text-xs normal-case tracking-normal text-hi">{fmtDuration(left)}</span>
      <span className="hidden lg:inline">{session.userId}</span>
    </div>
  );
}

/**
 * The navigation rail on the left: every screen one click (or Ctrl+number) away, grouped by what
 * you do there, with the quota and the session at its foot. It spends width instead of height, so
 * screens get the full window height; collapsed, it keeps only the icons.
 */
export function AppBar({ screen, onNavigate, onSearch, session, quota, preview, collapsed }: { screen: Screen; onNavigate: (s: Screen) => void; onSearch: () => void; session: ActiveSession; quota: HomeSummary['quota'] | undefined; preview: boolean; collapsed: boolean }) {
  return (
    <aside className={cn('ah flex h-full shrink-0 flex-col border-r border-border pitwall-sidebar text-hi', collapsed ? 'w-12' : 'w-52 lg:w-56')} aria-label="Pitwall">
      <div className={cn('flex h-12 shrink-0 items-center gap-2 border-b border-border', collapsed ? 'justify-center px-2' : 'px-3')}>
        <Logo className="h-6 w-6 shrink-0" />
        {!collapsed ? <span className="font-display text-lg font-extrabold uppercase tracking-wider">Pitwall</span> : null}
        {preview && !collapsed ? <span className="ml-auto border border-gold/50 px-1.5 py-0.5 font-body text-[9px] font-semibold uppercase tracking-widest text-gold">Preview</span> : null}
      </div>
      <div className="px-2 pt-3">
        <button
          type="button"
          onClick={onSearch}
          title="Search and commands · Ctrl+K"
          className={cn('ah-focus-ring flex w-full items-center gap-2 border border-border py-1.5 font-body text-[12px] text-md hover:border-border-hi hover:text-hi', collapsed ? 'justify-center px-0' : 'px-2.5')}
        >
          <Search className="h-4 w-4 shrink-0" aria-hidden="true" />
          {!collapsed ? <span className="min-w-0 flex-1 truncate text-left">Search, go, do…</span> : null}
          {!collapsed ? <kbd className="font-data text-[10px] text-lo">Ctrl K</kbd> : <span className="sr-only">Search and commands</span>}
        </button>
      </div>
      <nav aria-label="Workspaces" className="grid min-h-0 flex-1 auto-rows-min content-start gap-1 px-2 py-2">
        {SCREENS.filter(({ id }) => id !== 'settings').map(({ id, label, icon: Icon }, index) => {
          const active = screen === id;
          const divider = index > 0 && ['missions', 'workbench', 'portfolio', 'settings'].includes(id);
          return <div key={id} className={cn('grid', divider && 'mt-1 border-t border-border pt-1')}><button type="button" onClick={() => onNavigate(id)} aria-label={label}
            aria-current={active ? 'page' : undefined} title={label}
            className={cn('ah-focus-ring flex items-center gap-2.5 rounded-sm border-l-2 py-2 text-left text-[13px] font-semibold transition-colors [@media(min-height:850px)]:py-2.5',
              collapsed ? 'justify-center' : 'px-2.5', active ? 'border-accent bg-s3 text-hi' : 'border-transparent text-md hover:bg-s2 hover:text-hi')}>
            <Icon className={cn('h-4 w-4 shrink-0', active ? 'text-accent' : 'text-md')} aria-hidden="true" />
            {!collapsed ? <span className="truncate">{label}</span> : null}
          </button></div>;
        })}
      </nav>
      <div className={cn('shrink-0 border-t border-border p-2', collapsed && 'px-1')}>
        <details className="group relative">
          <summary aria-label="Account and settings" className={cn('ah-focus-ring flex cursor-pointer list-none items-center gap-2 rounded-md p-1.5 hover:bg-s2 [&::-webkit-details-marker]:hidden', collapsed && 'justify-center')}>
            <QuotaRing quota={quota} />
            {!collapsed ? <>
              <span className="grid min-w-0 flex-1">
                <span className="truncate text-xs font-semibold">{session.userId}</span>
                <span className="truncate text-[11px] text-md">{quota ? `${fmtInt(quota.remaining)} sims left` : 'Quota pending'}</span>
              </span>
              <ChevronUp className="h-3.5 w-3.5 text-lo group-open:rotate-180" aria-hidden="true" />
            </> : null}
          </summary>
          <div className={cn('absolute bottom-full z-30 mb-2 grid w-52 gap-1 rounded-md border border-border bg-s1 p-2 shadow-elevated', collapsed && 'left-0')}>
            <span className="truncate px-2 py-1 text-xs text-md" title={session.email}>{session.email}</span>
            <SessionPill session={session} />
            {([{ label: 'Settings', icon: SettingsIcon, section: 'session' }, { label: 'Notifications', icon: Bell, section: 'notifications' }, { label: 'Appearance', icon: BookOpen, section: 'appearance' }] as const).map(({ label, icon: Icon, section }) =>
              <button key={section} type="button" onClick={(event) => {
                const menu = event.currentTarget.closest('details');
                if (menu) menu.open = false;
                openSettings(section);
              }} className="ah-focus-ring flex items-center gap-2 rounded px-2 py-1.5 text-left text-xs text-hi hover:bg-s2">
                <Icon className="h-3.5 w-3.5 text-md" aria-hidden="true" />{label}
              </button>
            )}
          </div>
        </details>
      </div>
    </aside>
  );
}
