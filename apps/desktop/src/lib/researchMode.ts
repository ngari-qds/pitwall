/**
 * Cached display of the account's research mode. "ai" lets the
 * crew draft and review wherever a provider is connected; "rules" turns every AI-assisted feature
 * off across the app — the deterministic engines do everything — even when a key is set. It is a
 * single switch (Settings → AI & crew) read by `useCrew`, so flipping it hides or shows AI features
 * everywhere at once.
 */
export type ResearchMode = 'ai' | 'rules';

const KEY = 'pw.research.mode';

export function researchMode(): ResearchMode {
  try {
    return window.localStorage.getItem(KEY) === 'ai' ? 'ai' : 'rules';
  } catch {
    return 'rules';
  }
}

export function setResearchMode(mode: ResearchMode): void {
  try {
    window.localStorage.setItem(KEY, mode);
  } catch {
    // Storage blocked: the backend still enforces the account's mode.
  }
  // The same event the crew uses when a key changes, so every `useCrew` re-reads at once.
  window.dispatchEvent(new CustomEvent('pw:ai-changed'));
}
