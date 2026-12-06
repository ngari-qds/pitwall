import { useEffect, useState } from 'react';
import { Button, Callout, cn } from '@pitwall/ui';
import { Bot } from 'lucide-react';
import { api } from '../ipc';
import { openSettings } from '../lib/intent';
import { researchMode, type ResearchMode } from '../lib/researchMode';

/**
 * Who the crew is now: an AI provider, or the rules (and why), and whether AI is actually in use.
 * `ai` is true only when a provider is connected AND the global research mode is "ai" — so the
 * Rules-only switch hides AI everywhere even with a key set. Re-read when AI settings or the mode
 * change (both fire `pw:ai-changed`).
 */
export function useCrew(): { crew: string | null; ai: boolean; mode: ResearchMode } {
  const [crew, setCrew] = useState<string | null>(null);
  const [mode, setMode] = useState<ResearchMode>(researchMode);
  useEffect(() => {
    let live = true;
    const load = () => {
      setMode(researchMode());
      api
        .aiOverview()
        .then((o) => live && setCrew(o.crew))
        .catch(() => live && setCrew(null));
    };
    load();
    window.addEventListener('pw:ai-changed', load);
    return () => {
      live = false;
      window.removeEventListener('pw:ai-changed', load);
    };
  }, []);
  const providerAi = !!crew && !crew.toLowerCase().startsWith('rules');
  return { crew, ai: providerAi && mode === 'ai', mode };
}

/**
 * Says plainly what happens without an AI provider where AI would draft or decide: the rules do the
 * work (templates, the operator grammar and mutation draft every expression; the recommender plans;
 * the checks are rule-based), nothing AI-written is used, and where to add a key. Nothing shows
 * once a provider is connected, unless `always`.
 */
export function AiNotice({ what, className, always = false }: { what: string; className?: string; always?: boolean }) {
  const { crew, ai, mode } = useCrew();
  if (crew === null || (ai && !always)) return null;
  if (ai) {
    return (
      <p className={cn('flex items-center gap-1.5 text-[11px] text-lo', className)}>
        <Bot className="h-3.5 w-3.5 text-success-ink" aria-hidden="true" /> {what} by {crew}.
      </p>
    );
  }
  // Rules-only mode is on even though a provider is connected: say so, and offer to turn AI back on.
  if (mode === 'rules' && !!crew && !crew.toLowerCase().startsWith('rules')) {
    return (
      <Callout tone="gold" className={className} title="Rules-only mode is on">
        <span className="flex flex-wrap items-center justify-between gap-2">
          <span>{what} uses the rules: AI-assisted features are turned off across the app (Settings → AI &amp; crew). Nothing AI-written is used.</span>
          <Button size="sm" variant="outline" onClick={() => openSettings('ai')}>
            <Bot className="h-3.5 w-3.5" aria-hidden="true" /> Turn AI on
          </Button>
        </span>
      </Callout>
    );
  }
  const why = crew.match(/\((.*)\)/)?.[1];
  return (
    <Callout tone="gold" className={className} title="No AI provider connected">
      <span className="flex flex-wrap items-center justify-between gap-2">
        <span>
          {what} falls back to the rules{why ? ` (${why})` : ''}: templates, the operator grammar and mutation draft every expression, the recommender plans, and the checks are rule-based. Nothing AI-written is used.
        </span>
        <Button size="sm" variant="outline" onClick={() => openSettings('ai')}>
          <Bot className="h-3.5 w-3.5" aria-hidden="true" /> Add a key
        </Button>
      </span>
    </Callout>
  );
}
