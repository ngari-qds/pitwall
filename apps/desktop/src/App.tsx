import { useCallback, useEffect, useState } from 'react';
import toast, { Toaster } from 'react-hot-toast';
import { PageHeaderExtra, toastOptions } from '@pitwall/ui';
import { api, errorMessage, type AppInfo, type HomeSummary, type LicenseStatus, type SessionState } from './ipc';
import { ErrorBoundary } from './components/ErrorBoundary';
import { AppBar, SCREENS, type Screen } from './components/AppBar';
import { Backdrop } from './components/Backdrop';
import { CommandPalette } from './components/CommandPalette';
import { MusicChip, useMusicWake } from './components/MusicChip';
import { WindowGuard } from './components/WindowGuard';
import { ToastLimit, showNotice } from './lib/notices';
import { PotentialAlphaStack } from './components/PotentialAlpha';
import { Gate, LicenseGate, noteSessionActive } from './screens/Gate';
import { Home } from './screens/Home';
import { Workbench } from './screens/Workbench';
import { Queue } from './screens/Queue';
import { Alphas } from './screens/Alphas';
import { Data } from './screens/Data';
import { Settings } from './screens/Settings';
import { MissionControl } from './screens/MissionControl';
import { Portfolio } from './screens/Portfolio';
import { Research } from './screens/Research';
import { useSession } from './lib/useSession';
import { useRemembered } from './lib/useRemembered';
import { ScreenActive } from './lib/screenActive';
import { checkForUpdate, updatesSupported } from './lib/updater';
import { FloatingView } from './components/FloatingView';
import { floatingWindowId } from './lib/floatingWindow';

export function App() {
  const session = useSession();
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
    <>
      {session.state !== 'active' ? (
        <Gate session={session} />
      ) : !license ? (
        <Gate session={{ state: 'restoring' }} />
      ) : licensed ? (
        <Shell session={session} preview={info?.preview ?? false} />
      ) : (
        <LicenseGate status={license} onChange={setLicense} />
      )}
      <Toaster position="top-center" toastOptions={toastOptions} />
      <ToastLimit />
      <PotentialAlphaStack />
      <WindowGuard />
    </>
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
function Shell({ session, preview }: { session: Extract<SessionState, { state: 'active' }>; preview: boolean }) {
  // A reload (or a restart) opens the screen you were on, not the Pit Wall.
  const [stored, setScreen] = useRemembered<Screen>('screen', 'home');
  const screen: Screen = SCREENS.some((s) => s.id === stored) ? stored : 'home';
  const [visited, setVisited] = useState<Set<Screen>>(() => new Set([screen]));
  useEffect(() => {
    setVisited((v) => (v.has(screen) ? v : new Set(v).add(screen)));
  }, [screen]);
  const [palette, setPalette] = useState(false);
  useMusicWake();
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
                Update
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
      <AppBar screen={screen} onNavigate={setScreen} onSearch={() => setPalette(true)} session={session} quota={summary?.quota} preview={preview} />
      <CommandPalette open={palette} onClose={() => setPalette(false)} onNavigate={setScreen} />
      <PageHeaderExtra.Provider value={<MusicChip />}>
      <div className="relative min-w-0 flex-1 bg-base">
      <Backdrop />
      <main className="relative h-full overflow-y-auto">
        <div className="mx-auto h-full w-full max-w-[1760px] px-5 py-4 lg:px-8">
          {/* A screen stays mounted once visited, hidden while another shows: unsaved work, open
              steps and results survive switching screens; its polling pauses while hidden. */}
          {SCREENS.filter((s) => visited.has(s.id)).map(({ id }) => (
            <div key={id} hidden={id !== screen} className="h-full">
              <ScreenActive.Provider value={id === screen}>
                <ErrorBoundary name={SCREENS.find((s) => s.id === id)?.label ?? 'This screen'}>
                {id === 'home' ? <Home session={session} summary={summary} error={error} onRetry={refresh} onNavigate={setScreen} /> : null}
                {id === 'missions' ? <MissionControl /> : null}
                {id === 'workbench' ? <Workbench onOpenQueue={() => setScreen('queue')} onOpenMissions={() => setScreen('missions')} /> : null}
                {id === 'research' ? <Research /> : null}
                {id === 'queue' ? <Queue /> : null}
                {id === 'alphas' ? <Alphas syncedUntil={summary?.alphasSyncedUntil} pnl={summary?.pnl} onSynced={refresh} onOpenWorkbench={() => setScreen('workbench')} /> : null}
                {id === 'portfolio' ? <Portfolio /> : null}
                {id === 'data' ? <Data onOpenWorkbench={() => setScreen('workbench')} /> : null}
                {id === 'settings' ? <Settings session={session} /> : null}
                </ErrorBoundary>
              </ScreenActive.Provider>
            </div>
          ))}
        </div>
      </main>
      </div>
      </PageHeaderExtra.Provider>
    </div>
  );
}
