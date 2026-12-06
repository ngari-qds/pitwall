import { useEffect, useState } from 'react';
import { Badge, Button, Checkbox, Skeleton } from '@pitwall/ui';
import { ArrowLeft, Sparkles } from 'lucide-react';
import { api, errorMessage, type RecallHit, type RecordAnswer } from '../ipc';
import { openInResearch } from '../lib/hypothesis';
import { openAlpha, openQueue } from '../lib/intent';
import { useRemembered } from '../lib/useRemembered';
import type { Screen } from './AppBar';

const LABEL: Record<RecallHit['kind'], string> = {
  hypothesis: 'hypothesis',
  decision: 'decision',
  note: 'note',
  lesson: 'lesson',
  mission: 'mission',
  campaign: 'campaign',
  journal: 'journal',
  crew: 'crew',
  template: 'template',
  alpha: 'alpha',
  trial: 'simulation',
};

/** Where a hit opens: hypotheses (and their decisions and notes) in Research, alphas, notes on
 * an alpha and simulations with a result on the Alphas screen, other simulations in the Queue,
 * missions, campaigns, journals, lessons and crew talk in Mission Control, templates in the
 * Workbench. */
export function openHit(h: RecallHit, onNavigate: (s: Screen) => void) {
  // A simulation's ref is its alpha once BRAIN made one (alpha ids are short; trial ids are ULIDs).
  if (h.kind === 'alpha' || (h.kind === 'trial' && h.ref.length < 20)) openAlpha(h.ref);
  else if (h.kind === 'trial') openQueue('workbench');
  else if (h.kind === 'note' && h.title.startsWith('Note on ')) openAlpha(h.ref);
  else if (h.kind === 'hypothesis' || h.kind === 'decision' || h.kind === 'note') openInResearch(h.ref);
  else if (h.kind === 'template') onNavigate('workbench');
  else onNavigate('missions');
}

/** A passage with the matched words (in [ ]) marked. */
function Passage({ text }: { text: string }) {
  const parts = text.split(/(\[[^\]]*\])/g);
  return (
    <>
      {parts.map((p, i) =>
        p.startsWith('[') && p.endsWith(']') ? (
          <mark key={i} className="bg-accent/15 px-0.5 text-hi">
            {p.slice(1, -1)}
          </mark>
        ) : (
          <span key={i}>{p}</span>
        ),
      )}
    </>
  );
}

/** An answer with its [n] citations as links to the sources below. */
function Cited({ text, hits, onOpen }: { text: string; hits: RecallHit[]; onOpen: (h: RecallHit) => void }) {
  const parts = text.split(/(\[\d+(?:,\s*\d+)*\])/g);
  return (
    <p className="whitespace-pre-line text-sm leading-relaxed text-hi">
      {parts.map((p, i) => {
        const m = /^\[(\d+(?:,\s*\d+)*)\]$/.exec(p);
        if (!m) return <span key={i}>{p}</span>;
        return (
          <span key={i}>
            {m[1].split(',').map((n) => {
              const h = hits[Number(n.trim()) - 1];
              return h ? (
                <button key={n} type="button" className="ah-focus-ring mx-0.5 font-data text-xs text-accent-ink underline" title={h.title} onClick={() => onOpen(h)}>
                  [{n.trim()}]
                </button>
              ) : null;
            })}
          </span>
        );
      })}
    </p>
  );
}

/**
 * The answer to a question about your records: the matching places, best first, and (when you
 * let the crew use AI) a short answer that cites them. The search runs on this machine; with AI
 * on, the matching passages go to your AI provider as your AI settings allow.
 */
export function AskView({ question, onBack, onClose, onNavigate }: { question: string; onBack: () => void; onClose: () => void; onNavigate: (s: Screen) => void }) {
  const [useAi, setUseAi] = useRemembered('ask.ai', false);
  const [result, setResult] = useState<RecordAnswer | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setResult(null);
    setError(null);
    api
      .askRecords(question, useAi)
      .then((r) => live && setResult(r))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [question, useAi]);

  const open = (h: RecallHit) => {
    onClose();
    openHit(h, onNavigate);
  };

  return (
    <div className="grid gap-3 p-4">
      <div className="flex items-start gap-2">
        <Button size="sm" variant="ghost" onClick={onBack} aria-label="Back to the search" autoFocus>
          <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
        <p className="min-w-0 flex-1 pt-1 text-sm text-hi">“{question}”</p>
        <Checkbox className="min-h-0 text-xs" label="Let the crew answer" checked={useAi} onChange={(e) => setUseAi(e.target.checked)} title="Sends the matching passages to your AI provider, as your AI settings allow" />
      </div>
      {error ? <p className="text-sm text-gold-ink">{error}</p> : null}
      {!result && !error ? <Skeleton className="h-40" /> : null}
      {result ? (
        <>
          {result.answer ? (
            <div className="grid gap-1 border-l-2 border-accent bg-accent/5 px-3 py-2">
              <Cited text={result.answer} hits={result.hits} onOpen={open} />
              <span className="flex items-center gap-1 text-[10px] text-lo">
                <Sparkles className="h-3 w-3" aria-hidden="true" /> {result.by} · from the sources below only
              </span>
            </div>
          ) : useAi && result.hits.length ? (
            <p className="text-[11px] text-lo">No answer from the crew (no provider, AI off for it, or its answer cited something it was not given). The sources speak for themselves.</p>
          ) : null}
          {result.hits.length === 0 ? (
            <p className="py-6 text-center text-sm text-md">Nothing in your records matches. Try other words.</p>
          ) : (
            <ol className="grid max-h-[46vh] gap-1 overflow-y-auto pr-1">
              {result.hits.map((h, i) => (
                <li key={`${h.kind}${h.ref}${i}`}>
                  <button type="button" onClick={() => open(h)} className="ah-focus-ring grid w-full min-w-0 gap-0.5 border border-border px-3 py-2 text-left hover:border-border-hi">
                    <span className="flex min-w-0 items-center gap-2">
                      <span className="font-data text-[11px] text-lo">[{i + 1}]</span>
                      <Badge>{LABEL[h.kind]}</Badge>
                      <span className="min-w-0 flex-1 truncate text-sm text-hi">{h.title}</span>
                      <span className="font-data text-[10px] text-lo">{new Date(h.at).toLocaleDateString()}</span>
                    </span>
                    <span className="line-clamp-2 text-[11px] text-md">
                      <Passage text={h.snippet} />
                    </span>
                  </button>
                </li>
              ))}
            </ol>
          )}
        </>
      ) : null}
    </div>
  );
}
