/**
 * In-app updates. The installed desktop app checks a public release manifest (the `latest.json` on
 * the releases repo), and, when a newer signed build is there, downloads it, verifies its signature
 * against the public key baked into this build, installs it and relaunches. None of this works in
 * the browser preview (`pnpm dev`): there is no updater there, so every call returns "not available"
 * instead of throwing. The Tauri plugins are imported lazily so the preview bundle never loads them.
 */
import { inTauri } from '../ipc';
import { isEnabled } from './features';

export type UpdateCheck =
  | { available: true; version: string; notes: string; date: string | null }
  | { available: false; reason?: string };

/** The update found by the last successful check, kept so Install uses the very build Check found. */
let pending: import('@tauri-apps/plugin-updater').Update | null = null;
let checking: Promise<UpdateCheck> | null = null;
let lastCheck: { result: UpdateCheck; at: number } | null = null;

/** This system's name, for messages. */
function platformName(): string {
  const ua = typeof navigator === 'undefined' ? '' : navigator.userAgent;
  return /Windows/i.test(ua) ? 'Windows' : /Mac OS/i.test(ua) ? 'macOS' : /Linux/i.test(ua) ? 'Linux' : 'this system';
}

/** Whether in-app updates can run at all (the installed app, not the browser preview). */
export function updatesSupported(): boolean {
  return inTauri;
}

export function updateInstallSupported(): boolean {
  return inTauri && !isEnabled('owner');
}

export async function openReleaseDownloads(): Promise<void> {
  const { invoke } = await import('@tauri-apps/api/core');
  await invoke('open_release_downloads');
}

/** Looks for a newer release. Returns what was found, or why nothing could be checked. */
export function checkForUpdate(force = false): Promise<UpdateCheck> {
  if (checking) return checking;
  if (!force && lastCheck && Date.now() - lastCheck.at < 60_000) return Promise.resolve(lastCheck.result);
  checking = checkRelease().then((result) => {
    lastCheck = { result, at: Date.now() };
    return result;
  }).finally(() => { checking = null; });
  return checking;
}

async function checkRelease(): Promise<UpdateCheck> {
  if (!inTauri) return { available: false, reason: 'Updates run in the installed app, not the browser preview.' };
  pending = null;
  const { check } = await import('@tauri-apps/plugin-updater');
  let found: Awaited<ReturnType<typeof check>>;
  try {
    found = await check();
  } catch (e) {
    const msg = String((e as { message?: string })?.message ?? e);
    // The newest release exists but has no build for this system yet (each OS is published on its
    // own, so Linux may be out before Windows): nothing to install here, not a failure.
    if (/fallback platforms|platforms` object|platform .*not found/i.test(msg)) {
      return { available: false, reason: `A newer version is out, but not yet for ${platformName()}. Check again once it is published for it.` };
    }
    // An unsigned build (no public key yet) or an endpoint that has no release reads as a config
    // gap, not a failure the user caused.
    if (/pubkey|public key|signature|no such|not found|404/i.test(msg)) {
      return { available: false, reason: 'The signed release feed is temporarily unavailable.' };
    }
    throw new Error(msg);
  }
  pending = found;
  if (!found) return { available: false };
  return { available: true, version: found.version, notes: found.body ?? '', date: found.date ?? null };
}

/**
 * Downloads and installs the update the last check found, reporting progress (a fraction 0..1, or
 * `null` when the total size is unknown), then relaunches into the new version. Does not return on
 * success — the app restarts.
 */
export async function installPending(onProgress?: (fraction: number | null) => void): Promise<void> {
  if (!updateInstallSupported()) throw new Error('This build uses manual installation.');
  if (!pending) throw new Error('Check for an update first.');
  let total = 0;
  let got = 0;
  await pending.downloadAndInstall((e) => {
    switch (e.event) {
      case 'Started':
        total = e.data.contentLength ?? 0;
        onProgress?.(total ? 0 : null);
        break;
      case 'Progress':
        got += e.data.chunkLength;
        onProgress?.(total ? Math.min(1, got / total) : null);
        break;
      case 'Finished':
        onProgress?.(1);
        break;
    }
  });
  const { relaunch } = await import('@tauri-apps/plugin-process');
  await relaunch();
}
