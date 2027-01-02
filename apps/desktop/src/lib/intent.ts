// Opening a place on another screen: the target is written where that screen reads it on mount,
// then the screen is opened, and an event tells it in case it is already showing.


function put(key: string, value: unknown) {
  try {
    window.localStorage.setItem(`pw.${key}`, JSON.stringify(value));
  } catch {
    // Storage blocked: the screen opens as it was.
  }
}

export const WORKSPACE_SHORTCUTS = {
  repair: { screen: 'repair', label: 'Alpha Repair' },
  compare: { screen: 'research', label: 'Experiment Compare' },
  health: { screen: 'data', label: 'Data Health' },
  families: { screen: 'portfolio', label: 'Signal Families' },
  competitions: { screen: 'portfolio', label: 'Competitions' },
} as const;

export function openWorkspace(id: keyof typeof WORKSPACE_SHORTCUTS, alphaId?: string) {
  const { screen } = WORKSPACE_SHORTCUTS[id];
  put(`${screen}.destination`, { id, alphaId });
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: screen }));
  window.dispatchEvent(new CustomEvent(`pw:${screen}-destination`));
}

export function openWebResearchSource(url: string) {
  put('research.source', url);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'research' }));
  window.dispatchEvent(new CustomEvent('pw:research-source', { detail: url }));
}

/** Reads and forgets a one-off target left for a screen. */
export function take<T>(key: string): T | null {
  try {
    const raw = window.localStorage.getItem(`pw.${key}`);
    if (raw === null) return null;
    window.localStorage.removeItem(`pw.${key}`);
    return JSON.parse(raw) as T;
  } catch {
    return null;
  }
}

/** Opens an alpha's detail on the Alphas screen. */
export function openAlpha(alphaId: string) {
  put('alphas.open', alphaId);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'alphas' }));
  window.dispatchEvent(new CustomEvent('pw:alphas-open'));
}

/** Opens Data → Search fields with a field (or any words) already searched. */
export function openField(query: string) {
  put('data.search', query);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'data' }));
  window.dispatchEvent(new CustomEvent('pw:data-search', { detail: query }));
}

/** Opens Data at a specific tab, including from an already mounted screen. */
export function openData(tab: 'overview' | 'scopes' | 'jobs') {
  if (tab === 'jobs') { openQueue('now'); return; }
  put('data.open', tab);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'data' }));
  window.dispatchEvent(new CustomEvent('pw:data-open'));
}

/** Opens a section of Settings (stored where Settings remembers its section). */
export function openSettings(section: string) {
  put('settings.section', section);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'settings' }));
  window.dispatchEvent(new CustomEvent('pw:settings-section', { detail: section }));
}

/** Opens the Queue at a tab: `now`, a source (`workbench`, `invent`, `templates`, `superalpha`,
 * `campaign`, `checks`), `jobs` or `api`. */
export function openQueue(tab: string) {
  put('queue.tab', tab);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'queue' }));
  window.dispatchEvent(new CustomEvent('pw:queue-tab', { detail: tab }));
}

/** Opens a tab of Mission Control: `missions`, `autopilot`, `review`, `room`, `tasks`, `knowledge`
 * or `repair`. */
export function openMissions(tab: string, missionId?: string) {
  if (tab === 'tasks') { openQueue('now'); return; }
  put('missions.tab', tab);
  if (missionId) put('missions.open', missionId);
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'missions' }));
  window.dispatchEvent(new CustomEvent('pw:missions-tab', { detail: tab }));
  if (missionId) window.dispatchEvent(new Event('pw:missions-open'));
}
