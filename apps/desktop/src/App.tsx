import { lazy, Suspense, useCallback, useEffect, useState } from 'react';
import toast, { Toaster } from 'react-hot-toast';
import { toastOptions } from '@pitwall/ui';
import { api, errorMessage, inTauri, type AppInfo, type HomeSummary, type LicenseStatus, type SessionState } from './ipc';
import { ErrorBoundary } from './components/ErrorBoundary';
import { AppBar, SCREENS, type Screen } from './components/AppBar';
import { Backdrop } from './components/Backdrop';
import { CommandPalette } from './components/CommandPalette';
import { WindowBar } from './components/WindowBar';
import { WindowGuard } from './components/WindowGuard';
import { ToastLimit, showNotice } from './lib/notices';
import { PotentialAlphaStack } from './components/PotentialAlpha';
import { Gate, LicenseGate, noteSessionActive } from './screens/Gate';
import { Home } from './screens/Home';
import { Queue } from './screens/Queue';
import { useSession } from './lib/useSession';
import { useRemembered } from './lib/useRemembered';
import { ScreenActive } from './lib/screenActive';
import { checkForUpdate, updateInstallSupported, updatesSupported } from './lib/updater';
import { setResearchMode } from './lib/researchMode';
import { FloatingView } from './components/FloatingView';
import { floatingWindowId } from './lib/floatingWindow';

const Workbench = lazy(() => import('./screens/Workbench').then((module) => ({ default: module.Workbench })));
const Alphas = lazy(() => import('./screens/Alphas').then((module) => ({ default: module.Alphas })));
const Data = lazy(() => import('./screens/Data').then((module) => ({ default: module.Data })));
const Settings = lazy(() => import('./screens/Settings').then((module) => ({ default: module.Settings })));
const MissionControl = lazy(() => import('./screens/MissionControl').then((module) => ({ default: module.MissionControl })));
const Portfolio = lazy(() => import('./screens/Portfolio').then((module) => ({ default: module.Portfolio })));
const Research = lazy(() => import('./screens/Research').then((module) => ({ default: module.Research })));
const ResearchRoadmap = lazy(() => import('./components/ResearchRoadmap').then((module) => ({ default: module.ResearchRoadmap })));

export function App() {
  const session = useSession();
  const [collapsed, setCollapsed] = useRemembered('nav.collapsed', false);
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => {
    api.appInfo().then(setInfo);
  }, []);
  // Once a session was active, a later biometric check opens only when you ask.
  useEffect(() => {
    if (session.state === 'active') noteSessionActive();
  }, [session.state]);
  const [license, setLicense] = useLicense(session.state === 'active');
  const licensed = license?.state === 'valid' || license?.state === 'notRequired';
  // A floating panel window (opened with ?pwwindow=…) renders just that panel, not the whole app.
  const floating = floatingWindowId();
  if (floating) {
    return (
      <>
        <FloatingView id={floating} active={session.state === 'active'} />
        <Toaster position="top-center" toastOptions={toastOptions} />
      </>
    );
  }
  return (
    <div className="flex h-full min-h-0 flex-col">
      {inTauri || session.state === 'active' ? <WindowBar collapsed={collapsed} onToggle={licensed && session.state === 'active' ? () => setCollapsed(!collapsed) : undefined} /> : null}
      <div className="min-h-0 flex-1">
      {session.state !== 'active' ? (
        <Gate session={session} />
      ) : !license ? (
        <Gate session={{ state: 'restoring' }} />
      ) : licensed ? (
        <Shell session={session} preview={info?.preview ?? false} collapsed={collapsed} />
      ) : (
        <LicenseGate status={license} onChange={setLicense} />
      )}
      </div>
      <Toaster position="top-center" toastOptions={toastOptions} />
      <ToastLimit />
      <PotentialAlphaStack />
      <WindowGuard />
    </div>
  );
}

/** Days before a licence's end when the app starts saying so. */
const LICENSE_WARN_DAYS = 14;

/**
 * The licence check of the signed-in account: read once a session is active, again when a command
 * comes back `unlicensed` (it expired while the app ran). Null while unknown or signed out.
 */
function useLicense(active: boolean): [LicenseStatus | null, (s: LicenseStatus) => void] {
  const [status, setStatus] = useState<LicenseStatus | null>(null);
  useEffect(() => {
    if (!active) {
      setStatus(null);
      return;
    }
    let live = true;
    const check = () =>
      api.licenseStatus().then(
        (s) => live && setStatus(s),
        // The check itself failed: let the core decide on the next command rather than lock out.
        () => live && setStatus((cur) => cur ?? { state: 'notRequired', userId: null, name: null, licensedUser: null, expires: null, message: null }),
      );
    check();
    window.addEventListener('pw:unlicensed', check);
    return () => {
      live = false;
      window.removeEventListener('pw:unlicensed', check);
    };
  }, [active]);
  useEffect(() => {
    if (status?.state !== 'valid' || !status.expires) return;
    const days = Math.floor((status.expires * 1000 - Date.now()) / 86_400_000);
    if (days <= LICENSE_WARN_DAYS) {
      toast(`Your Pitwall licence ends in ${Math.max(days, 0)} day${days === 1 ? '' : 's'}. Ask for a new one before then.`, { id: 'licence-ending', duration: 10_000 });
    }
  }, [status]);
  return [status, setStatus];
}

/** The signed-in application. Nothing here renders without an active session. */
function Shell({ session, preview, collapsed }: { session: Extract<SessionState, { state: 'active' }>; preview: boolean; collapsed: boolean }) {
  useEffect(() => {
    let active = true;
    api.researchMode().then((mode) => { if (active) setResearchMode(mode); }).catch(() => undefined);
    return () => { active = false; };
  }, [session.userId]);
  // A reload (or a restart) opens the screen you were on, not the Pit Wall.
  const [stored, setScreen] = useRemembered<Screen>('screen', 'home');
  const screen: Screen = SCREENS.some((s) => s.id === stored) ? stored : 'home';
  const [visited, setVisited] = useState<Set<Screen>>(() => new Set([screen]));
  useEffect(() => {
    setVisited((v) => (v.has(screen) ? v : new Set(v).add(screen)));
  }, [screen]);
  const [palette, setPalette] = useState(false);
  const [roadmapSeen, setRoadmapSeen] = useRemembered('roadmap.seen', false);
  const [roadmapRequested, setRoadmapRequested] = useState(false);
  useEffect(() => {
    const search = () => setPalette(true);
    const guide = () => setRoadmapRequested(true);
    window.addEventListener('pw:command-palette', search);
    window.addEventListener('pw:roadmap', guide);
    return () => {
      window.removeEventListener('pw:command-palette', search);
      window.removeEventListener('pw:roadmap', guide);
    };
  }, []);
  const [summary, setSummary] = useState<HomeSummary>();
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(() => {
    api
      .homeSummary()
      .then((s) => {
        setSummary(s);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, []);

  useEffect(() => {
    refresh();
    const id = setInterval(refresh, 30_000);
    return () => clearInterval(id);
  }, [refresh]);

  // Notices from background work (simulations done, quota low, syncs done) appear as toasts too.
  useEffect(() => {
    let stop: (() => void) | undefined;
    api.onNotice(showNotice).then((s) => (stop = s));
    return () => stop?.();
  }, []);

  // Once on launch, quietly look for a newer Pitwall. If there is one, offer it as a dismissible
  // toast that opens Settings → Updates; silent otherwise (a missing channel never nags on start).
  useEffect(() => {
    if (!updatesSupported()) return;
    let live = true;
    checkForUpdate()
      .then((r) => {
        if (!live || !r.available) return;
        toast(
          (t) => (
            <span className="flex items-center gap-3">
              <span className="text-sm">Pitwall {r.version} is available</span>
              <button
                type="button"
                className="ah-focus-ring shrink-0 border border-accent bg-accent/10 px-2 py-0.5 text-xs font-semibold uppercase tracking-wide text-accent-ink"
                onClick={() => {
                  toast.dismiss(t.id);
                  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'settings' }));
                  window.dispatchEvent(new CustomEvent('pw:settings-section', { detail: 'updates' }));
                }}
              >
                {updateInstallSupported() ? 'Update' : 'Details'}
              </button>
            </span>
          ),
          { duration: 10_000 },
        );
      })
      .catch(() => {
        /* A launch check never interrupts: an unreachable channel is silent here. */
      });
    return () => {
      live = false;
    };
  }, []);

  // Other screens open one another (a hypothesis in Research, the Workbench under a hypothesis).
  useEffect(() => {
    const go = (e: Event) => {
      const target = SCREENS.find((s) => s.id === (e as CustomEvent<string>).detail);
      if (target) setScreen(target.id);
    };
    window.addEventListener('pw:navigate', go);
    return () => window.removeEventListener('pw:navigate', go);
  }, []);

  // Ctrl/Cmd + 1..9 switches screens; Ctrl/Cmd + K opens the command palette.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      if (e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setPalette((p) => !p);
        return;
      }
      const target = SCREENS.find((s) => s.key === e.key);
      if (target) {
        e.preventDefault();
        setScreen(target.id);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  return (
    <div className="flex h-full">
      <AppBar screen={screen} onNavigate={setScreen} onSearch={() => setPalette(true)} session={session} quota={summary?.quota} preview={preview} collapsed={collapsed} />
      <CommandPalette open={palette} onClose={() => setPalette(false)} onNavigate={setScreen} />
      {(!roadmapSeen || roadmapRequested) && !palette ? <Suspense fallback={null}>
        <ResearchRoadmap onNavigate={setScreen} onClose={() => { setRoadmapSeen(true); setRoadmapRequested(false); }} />
      </Suspense> : null}
      <div className="relative min-w-0 flex-1 bg-base">
      <Backdrop />
      <main className="pw-terminal relative h-full overflow-y-auto overflow-x-hidden">
        <div className="h-full w-full min-w-0 px-3 py-3 lg:px-4 xl:px-5">
          {/* A screen stays mounted once visited, hidden while another shows: unsaved work, open
              steps and results survive switching screens; its polling pauses while hidden. */}
          {SCREENS.filter((s) => s.id === screen || visited.has(s.id)).map(({ id }) => (
            <div key={id} hidden={id !== screen} className="h-full min-w-0" data-workspace={id}>
              <ScreenActive.Provider value={id === screen}>
                <ErrorBoundary name={SCREENS.find((s) => s.id === id)?.label ?? 'This screen'}>
                <Suspense fallback={<p className="p-4 text-sm text-lo" role="status">Opening {SCREENS.find((s) => s.id === id)?.label ?? 'screen'}…</p>}>
                {id === 'home' ? <Home session={session} summary={summary} error={error} onRetry={refresh} onNavigate={setScreen} /> : null}
                {id === 'missions' ? <MissionControl /> : null}
                {id === 'workbench' ? <Workbench onOpenQueue={() => setScreen('queue')} onOpenMissions={() => setScreen('missions')} /> : null}
                {id === 'research' ? <Research /> : null}
                {id === 'queue' ? <Queue /> : null}
                {id === 'alphas' ? <Alphas key={session.userId} accountId={session.userId} syncedUntil={summary?.alphasSyncedUntil} pnl={summary?.pnl} onSynced={refresh} onOpenWorkbench={() => setScreen('workbench')} /> : null}
                {id === 'portfolio' ? <Portfolio /> : null}
                {id === 'data' ? <Data key={session.userId} accountId={session.userId} onOpenWorkbench={() => setScreen('workbench')} /> : null}
                {id === 'settings' ? <Settings session={session} /> : null}
                </Suspense>
                </ErrorBoundary>
              </ScreenActive.Provider>
            </div>
          ))}
        </div>
      </main>
      </div>
    </div>
  );
}
