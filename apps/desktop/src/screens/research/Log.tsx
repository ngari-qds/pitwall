import { useState } from 'react';
import { Badge, Button, Textarea } from '@pitwall/ui';
import { MessageSquarePlus } from 'lucide-react';
import type { HypothesisView } from '../../ipc';
import { DECISION_LABEL } from '../../lib/hypothesis';
import { fmtTime } from '../mission/shared';

const DECISION_TONE: Record<string, 'neutral' | 'accent' | 'gold' | 'danger' | 'success'> = {
  seal: 'accent',
  unseal: 'gold',
  activate: 'accent',
  park: 'gold',
  kill: 'danger',
  graduate: 'success',
  pick_variant: 'neutral',
};

/**
 * What happened, in order: every decision with its reason (never edited), and notes, which are how
 * second thoughts get recorded once a plan is sealed.
 */
export function Log({ view, onNote, busy }: { view: HypothesisView; onNote: (body: string) => Promise<boolean>; busy: boolean }) {
  const [note, setNote] = useState('');
  const events = [
    ...view.decisions.map((d) => ({ at: d.at, key: d.id, kind: 'decision' as const, d })),
    ...view.notes.map((n) => ({ at: n.createdAt, key: n.id, kind: 'note' as const, n })),
  ].sort((a, b) => b.at - a.at);
  return (
    <div className="grid gap-4">
      <form
        className="grid gap-2"
        onSubmit={async (e) => {
          e.preventDefault();
          if (note.trim() && (await onNote(note))) setNote('');
        }}
      >
        <Textarea value={note} onChange={(e) => setNote(e.target.value)} rows={2} placeholder="A note: what you saw, what you will try next, why you changed course" aria-label="Note" />
        <div className="flex justify-end">
          <Button type="submit" size="sm" variant="outline" loading={busy} disabled={!note.trim()}>
            <MessageSquarePlus className="h-3.5 w-3.5" aria-hidden="true" /> Add note
          </Button>
        </div>
      </form>
      <ol className="grid gap-3 border-l border-border pl-4">
        {events.map((e) => (
          <li key={e.key} className="relative">
            <span className="absolute -left-[21px] top-1.5 h-2 w-2 bg-border-hi" aria-hidden="true" />
            {e.kind === 'decision' ? (
              <div className="grid gap-1">
                <span className="flex flex-wrap items-center gap-2">
                  <Badge variant={DECISION_TONE[e.d.kind] ?? 'neutral'}>{DECISION_LABEL[e.d.kind] ?? e.d.kind}</Badge>
                  <span className="font-data text-[10px] text-lo">{fmtTime(e.at)}</span>
                </span>
                {e.d.rationale ? <p className="whitespace-pre-wrap break-words text-sm text-md">{e.d.rationale}</p> : null}
                {e.d.trialIds.length ? <p className="break-all font-data text-[10px] text-lo">Trials: {e.d.trialIds.join(', ')}</p> : null}
              </div>
            ) : (
              <div className="grid gap-1">
                <span className="font-data text-[10px] text-lo">Note · {fmtTime(e.at)}</span>
                <p className="whitespace-pre-wrap break-words text-sm text-hi">{e.n.body}</p>
              </div>
            )}
          </li>
        ))}
        {events.length === 0 ? <li className="text-sm text-lo">Nothing recorded yet.</li> : null}
      </ol>
    </div>
  );
}
