import { useEffect, useState } from 'react';
import { Badge, Button, NativeSelect, Textarea, cn } from '@pitwall/ui';
import { Bot, Plus, Sparkles } from 'lucide-react';
import { errorMessage, type SimSettings, type StructureClass, type Written, type WrittenDraft, type WriteRequest } from '../ipc';
import { WRITE_DONE, lastWrite, noteOf, pendingWrite, startWrite } from '../lib/aiWrites';
import { openSettings } from '../lib/intent';
import { useRemembered } from '../lib/useRemembered';
import { useCrew } from './AiNotice';

/**
 * "Write with AI": your idea in your words, and the AI Engineer writes it for the scope you are in
 * (Regular alphas, or SuperAlpha selection and combo pairs). Everything it writes is checked like a
 * simulation before you see it; you pick what to use (or the bench places them
 * itself). A request keeps running when you leave and its drafts are here when you come back.
 * Without a provider it says so and where to add one; when the Engineer fails, it says why.
 */
export function AiWrite({
  kind,
  settings,
  structures,
  own,
  use,
  useLabel = 'Use',
  id,
  land,
  className,
  brief,
  accept,
  superGoal,
}: {
  kind: 'alpha' | 'superalpha';
  settings: SimSettings | null;
  structures?: StructureClass[];
  own?: boolean | null;
  use: (d: WrittenDraft) => void;
  useLabel?: string;
  /** Where the idea and the last drafts are remembered. */
  id: string;
  /** Where the drafts will be found once written (said when they land). */
  /** Inserts what was written where it is used, whether or not this screen is open. */
  land?: (out: Written) => void;
  className?: string;
  brief?: string;
  superGoal?: WriteRequest['superGoal'];
  accept?: (draft: WrittenDraft) => boolean;
}) {
  const crew = useCrew();
  const [idea, setIdea] = useRemembered(`aiwrite.${id}`, '');
  const [count, setCount] = useState(4);
  const [busy, setBusy] = useState(() => pendingWrite(id) !== null);
  const [drafts, setDrafts] = useState<WrittenDraft[] | null>(() => lastWrite(id)?.drafts ?? null);
  const [note, setNote] = useState<string | null>(() => lastWrite(id)?.note ?? null);

  // A request asked before you left keeps running; its drafts show here when it lands.
  useEffect(() => {
    const show = () => {
      const w = lastWrite(id);
      setDrafts(w?.drafts ?? null);
      setNote(w?.note ?? null);
      setBusy(pendingWrite(id) !== null);
    };
    const onDone = (e: Event) => {
      if ((e as CustomEvent<string>).detail === id) show();
    };
    window.addEventListener(WRITE_DONE, onDone);
    const running = pendingWrite(id);
    if (running) void running.catch(() => undefined).finally(show);
    return () => window.removeEventListener(WRITE_DONE, onDone);
  }, [id]);

  async function write() {
    if (!settings) return;
    setBusy(true);
    setNote(null);
    try {
      const out = await startWrite(id, { kind, settings, idea: [brief, idea.trim()].filter(Boolean).join('\n'), count, structures: structures ?? [], own: own ?? null, superGoal }, land);
      setDrafts(out.drafts);
      setNote(noteOf(out));
    } catch (error) {
      setNote(errorMessage(error));
    } finally {
      setBusy(pendingWrite(id) !== null);
    }
  }

  if (crew.crew !== null && !crew.ai) {
    return (
      <div className={cn('flex flex-wrap items-center justify-between gap-2 border border-border px-3 py-2 text-xs text-md', className)}>
        <span className="flex items-center gap-1.5">
          <Bot className="h-3.5 w-3.5 text-lo" aria-hidden="true" /> Write with AI needs an AI provider.
        </span>
        <Button size="sm" variant="outline" onClick={() => openSettings('ai')}>
          Add a key
        </Button>
      </div>
    );
  }

  return (
    <div className={cn('grid gap-2', className)}>
      <div className="flex min-w-0 items-start gap-2">
        <Textarea
          rows={2}
          className="min-w-0 flex-1 text-xs"
          value={idea}
          onChange={(e) => setIdea(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) void write();
          }}
          placeholder={kind === 'superalpha' ? 'Your idea (optional): leave it empty and the Engineer decides from your live alphas, avoiding what was tried before' : 'Your idea (optional): leave it empty and the Engineer decides, aiming to diversify your live alphas'}
          aria-label="Your idea for the AI Engineer"
        />
        <div className="grid shrink-0 gap-1.5">
          <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={count} onChange={(e) => setCount(Number(e.target.value))} aria-label="How many">
            {[2, 4, 6, 8, 12].map((n) => (
              <option key={n} value={n}>
                {n} drafts
              </option>
            ))}
          </NativeSelect>
          <Button size="sm" variant="accent" loading={busy} disabled={!settings} onClick={write} title={idea.trim() ? (crew.crew ?? undefined) : 'No idea written: the AI Engineer decides from your live alphas'}>
            <Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> {idea.trim() ? 'Write with AI' : 'Let AI decide'}
          </Button>
        </div>
      </div>
      {note ? <p className={cn('text-[11px]', drafts?.length ? 'text-lo' : 'text-danger-ink')}>{note}</p> : null}
      {drafts?.length && accept && !drafts.some(accept) ? <p role="status" className="text-xs text-lo">The model returned no drafts that match this step.</p> : null}
      {drafts?.some((draft) => !accept || accept(draft)) ? (
        <ul className="grid max-h-56 gap-1.5 overflow-y-auto pr-1" aria-label="What the AI Engineer wrote">
          {drafts.filter((draft) => !accept || accept(draft)).map((d, i) => (
            <li key={i} className="flex min-w-0 items-start gap-2 border border-border px-2.5 py-1.5">
              <div className="grid min-w-0 flex-1 gap-0.5">
                {kind === 'superalpha' ? (
                  <>
                    <code className="break-all font-data text-[11px] text-hi">selection: {d.selection}</code>
                    <code className="break-all font-data text-[11px] text-md">combo: {d.combo}</code>
                  </>
                ) : (
                  <code className="break-all font-data text-[11px] text-hi">{d.expression}</code>
                )}
                <span className="text-[10px] text-lo">{d.rationale}</span>
                <span className="flex gap-1">
                  {d.preflight.structure ? <Badge variant="neutral">{d.preflight.structure}</Badge> : null}
                  <Badge variant="success">checks pass</Badge>
                </span>
              </div>
              <Button size="sm" variant="outline" onClick={() => use(d)}>
                <Plus className="h-3.5 w-3.5" aria-hidden="true" /> {useLabel}
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
