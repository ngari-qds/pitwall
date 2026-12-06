/**
 * Build-time feature locking, the web-view half of `pw_auto::features`.
 *
 * A shared build sets `PITWALL_LOCK` (comma-separated feature ids) at build time. Vite replaces
 * `__PITWALL_LOCKED__` with that list, and a plugin swaps each locked screen's module for an empty
 * stub, so a locked feature's code is not in the bundle at all — it is absent, not merely hidden.
 * The same list is served by the `features` IPC command, so the Rust side and the web view agree.
 */

// Replaced at build time by Vite's `define`. Always an array in a real build; a bare reference in
// a test runner throws, so it is read defensively.
declare const __PITWALL_LOCKED__: string[];

const LOCKED: readonly string[] = (() => {
  try {
    return Array.isArray(__PITWALL_LOCKED__) ? __PITWALL_LOCKED__.map((s) => s.toLowerCase()) : [];
  } catch {
    return [];
  }
})();

/** Whether a feature is locked out of this build (its screen, IPC command and CLI are absent). */
export function isLocked(id: string): boolean {
  return LOCKED.includes(id.toLowerCase());
}

/** Whether a feature is present in this build. */
export function isEnabled(id: string): boolean {
  return !isLocked(id);
}

/** Every locked feature id in this build. */
export function lockedFeatures(): readonly string[] {
  return LOCKED;
}
