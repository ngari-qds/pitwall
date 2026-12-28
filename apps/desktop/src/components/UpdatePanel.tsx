import { useEffect, useState } from 'react';
import { Badge, Button, Callout } from '@pitwall/ui';
import { DownloadCloud, RefreshCw, RotateCw } from 'lucide-react';
import toast from 'react-hot-toast';
import { errorMessage } from '../ipc';
import { checkForUpdate, installPending, openReleaseDownloads, updateInstallSupported, updatesSupported, type UpdateCheck } from '../lib/updater';

/**
 * Updates, in Settings: the version you run, a button that checks the release channel, and — when a
 * newer signed build is there — one that downloads it, installs it and relaunches. In the browser
 * preview there is no updater, so the panel says so instead of offering a button that cannot work.
 */
export function UpdatePanel({ version }: { version?: string | null }) {
  const supported = updatesSupported();
  const installable = updateInstallSupported();
  const [result, setResult] = useState<UpdateCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<number | null>(null);
  const [packageError, setPackageError] = useState(false);

  useEffect(() => {
    if (!supported) return;
    let live = true;
    setChecking(true);
    checkForUpdate().then(
      (next) => { if (live) setResult(next); },
      () => { if (live) setResult({ available: false, reason: 'Could not reach the release feed. Try checking again.' }); },
    ).finally(() => { if (live) setChecking(false); });
    return () => { live = false; };
  }, [supported]);

  async function check() {
    setChecking(true);
    try {
      const r = await checkForUpdate(true);
      setResult(r);
      if (!r.available && r.reason == null) toast.success('You are on the latest version');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setChecking(false);
    }
  }

  async function install() {
    setPackageError(false);
    setInstalling(true);
    setProgress(0);
    try {
      await installPending(setProgress);
      // The app relaunches into the new version; this line is not reached on success.
    } catch (e) {
      const message = errorMessage(e);
      if (/invalid updater binary format/i.test(message)) setPackageError(true);
      else toast.error(message);
      setInstalling(false);
      setProgress(null);
    }
  }

  return (
    <div className="grid w-full min-w-0 gap-3">
      <div className="flex flex-wrap items-center gap-3">
        <span className="text-sm text-md">
          You are running <span className="font-data text-hi">Pitwall {version ?? '—'}</span>
        </span>
        {result?.available ? <Badge variant="accent">{result.version} available</Badge> : null}
      </div>

      {supported ? (
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" loading={checking} disabled={installing} onClick={check}>
            <RefreshCw className="h-4 w-4" aria-hidden="true" /> Check for updates
          </Button>
          {result?.available && installable ? (
            <Button variant="accent" loading={installing} onClick={install}>
              <DownloadCloud className="h-4 w-4" aria-hidden="true" />
              {installing ? (progress == null ? 'Downloading…' : `Installing ${Math.round(progress * 100)}%`) : `Update to ${result.version} and restart`}
            </Button>
          ) : null}
        </div>
      ) : (
        <Callout tone="gold">Updates run in the installed Pitwall app. In the browser preview there is nothing to update.</Callout>
      )}

      {installing && progress != null ? (
        <div className="h-1.5 w-full max-w-md overflow-hidden rounded bg-s2" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progress * 100)}>
          <div className="h-full bg-accent-solid transition-[width]" style={{ width: `${Math.round(progress * 100)}%` }} />
        </div>
      ) : null}
      {packageError ? <Callout tone="gold">
        <div className="flex flex-wrap items-center gap-2">
          <p className="text-xs">The downloaded update does not match this installation package. Use the current release’s installer for your system.</p>
          <Button size="sm" variant="outline" onClick={() => void openReleaseDownloads().catch((error) => toast.error(errorMessage(error)))}>Open release downloads</Button>
        </div>
      </Callout> : null}

      {result?.available ? (
        <Callout tone="accent">
          <div className="grid gap-1">
            <span className="flex items-center gap-2 font-semibold text-hi">
              <RotateCw className="h-4 w-4" aria-hidden="true" /> Version {result.version}
              {result.date ? <span className="font-data text-[11px] font-normal text-lo">{result.date.slice(0, 10)}</span> : null}
            </span>
            {result.notes ? <p className="whitespace-pre-wrap text-xs text-md">{result.notes}</p> : null}
            <p className="text-[11px] text-lo">{installable
              ? 'Pitwall verifies the release signature before installing and restarting.'
              : 'Owner builds use this feed for version notices. Build and install your owner copy from source.'}</p>
          </div>
        </Callout>
      ) : result && !result.available ? (
        <Callout tone={result.reason ? 'gold' : 'success'}>{result.reason ?? 'You are on the latest version.'}</Callout>
      ) : null}
    </div>
  );
}
