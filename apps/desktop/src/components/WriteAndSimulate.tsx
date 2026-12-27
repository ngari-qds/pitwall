import { useState } from 'react';
import { Button, NativeSelect, Textarea } from '@pitwall/ui';
import { Bot, Play, Sparkles } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type ManualRequest, type SimSettings } from '../ipc';
import { useRemembered } from '../lib/useRemembered';
import { useCrew } from './AiNotice';

const COUNTS = [4, 8, 12, 20] as const;

/**
 * One click from an idea to simulations: drafts a batch — by the AI Engineer or by the rules (the
 * operator grammar and templates), your choice when a provider is connected — keeps only the drafts
 * that pass every check in this scope, and queues all of them on the settings you chose. Results
 * arrive in the Queue and Results as each simulation finishes.
 */
export function WriteAndSimulate({ settings }: { settings: SimSettings | null }) {
  const { crew } = useCrew();
  const hasProvider = !!crew && !crew.toLowerCase().startsWith('rules');
  const [idea, setIdea] = useRemembered('writeandsim.idea', '');
  const [count, setCount] = useRemembered<number>('writeandsim.count', 8);
  const [busy, setBusy] = useState<'ai' | 'rules' | null>(null);
  const [choosing, setChoosing] = useState(false);
  const [draftError, setDraftError] = useState<string | null>(null);
  const [last, setLast] = useState<{ queued: string[]; refused: number; dropped: number; engine: string } | null>(null);

  async function run(engine: 'ai' | 'rules') {
    if (!settings) return;
    setChoosing(false);
    setBusy(engine);
    setDraftError(null);
    try {
      let expressions: string[];
      let dropped = 0;
      if (engine === 'ai') {
        const out = await api.aiWrite({ kind: 'alpha', settings, idea: idea.trim(), count });
        expressions = out.drafts.filter((d) => d.preflight.simulatable && d.expression).map((d) => d.expression);
        dropped = out.dropped;
        if (!expressions.length) {
          setDraftError(out.error ?? 'No AI drafts passed the checks. Try the rules or change the research idea.');
          return;
        }
      } else {
        const out = await api.workbenchInvent({
          settings,
          count,
          strategy: 'balanced',
          categories: [],
          datasets: [],
          fields: [],
          datasetGroups: false,
          structures: [],
          kinds: [],
          templates: true,
          ai: false,
          seed: Date.now(),
        });
        expressions = out.ideas.filter((i) => i.preflight.simulatable).map((i) => i.expression);
        if (!expressions.length) {
          toast.error(out.notes?.[0] ?? 'The rules drafted nothing new in this scope — sync its data fields and operators on the Data screen', { duration: 9000 });
          return;
        }
      }
      const label = engine === 'ai' ? 'write & simulate · AI' : 'write & simulate · rules';
      const requests: ManualRequest[] = [...new Set(expressions)].map((expression) => ({ expression, settings, label, kind: 'REGULAR' }));
      const q = await api.simQueue(requests, false);
      const queued = q.filter((x) => x.trialId).map((x) => x.expression);
      const refused = q.filter((x) => x.error);
      setLast({ queued, refused: refused.length, dropped, engine: engine === 'ai' ? 'the AI Engineer' : 'the rules' });
      if (engine === 'rules') toast.success(
        `${queued.length} simulation(s) queued from the rules${refused.length ? ` · ${refused.length} not sent: ${refused[0].error}` : ''}`,
        { duration: 9000 },
      );
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  const start = () => (hasProvider ? setChoosing(true) : void run('rules'));
  return (
    <div className="grid min-w-0 gap-2">
      <Textarea
        rows={2}
        className="min-w-0 text-xs"
        value={idea}
        onChange={(e) => setIdea(e.target.value)}
        placeholder="Your idea (optional, AI only): leave it empty and the batch aims to diversify your live alphas"
        aria-label="Idea for the batch"
      />
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={count} onChange={(e) => setCount(Number(e.target.value))} aria-label="How many to write and simulate">
          {COUNTS.map((n) => (
            <option key={n} value={n}>
              {n} alphas
            </option>
          ))}
        </NativeSelect>
        {choosing ? (
          <span className="inline-flex flex-wrap items-center gap-1" role="group" aria-label="Write this batch with AI or with the rules">
            <Button size="sm" variant="accent" loading={busy === 'ai'} disabled={!!busy} onClick={() => void run('ai')} title={crew ?? undefined}>
              <Bot className="h-3.5 w-3.5" aria-hidden="true" /> Use AI
            </Button>
            <Button size="sm" variant="outline" loading={busy === 'rules'} disabled={!!busy} onClick={() => void run('rules')} title="The operator grammar and your templates — no AI">
              Use the rules
            </Button>
            <Button size="sm" variant="ghost" disabled={!!busy} onClick={() => setChoosing(false)}>
              Cancel
            </Button>
          </span>
        ) : (
          <Button size="sm" variant="accent" loading={!!busy} disabled={!settings} onClick={start} title={settings ? `Write ${count} alphas and simulate every one that passes the checks, on the chosen settings` : 'Choose settings first (Settings step)'}>
            <Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> Write &amp; simulate {count}
          </Button>
        )}
      </div>
      <p className="text-[11px] leading-relaxed text-lo">
        {settings ? `On ${settings.region} · D${settings.delay} · ${settings.universe} · ${settings.neutralization}. ` : 'Choose settings first. '}
        Every draft is checked like a simulation first; only those that pass are sent, each one simulation against your quota.
      </p>
      {draftError ? <p role="status" className="text-xs text-danger-ink">{draftError}</p> : null}
      {last ? (
        <div className="grid min-w-0 gap-1 border border-border px-2.5 py-2">
          <p className="flex items-center gap-1.5 text-[11px] text-md">
            <Play className="h-3 w-3 text-success-ink" aria-hidden="true" /> {last.queued.length} queued from {last.engine}
            {last.dropped ? ` · ${last.dropped} drafts failed checks` : ''}
            {last.refused ? ` · ${last.refused} not sent` : ''} — results arrive in the Queue and Results.
          </p>
          <ul className="grid max-h-32 gap-0.5 overflow-y-auto pr-1">
            {last.queued.map((e) => (
              <li key={e} className="truncate font-data text-[10px] text-lo" title={e}>
                {e}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
