import { useState } from 'react';
import { Button, Callout, Checkbox, Textarea } from '@pitwall/ui';
import { Archive, Eye, GraduationCap, Lock, Play, RotateCcw, Skull, Trash2 } from 'lucide-react';
import type { HypothesisStatus, HypothesisView } from '../../ipc';
import { simulateUnder, takesTrials } from '../../lib/hypothesis';

export type Action = 'seal' | 'unseal' | 'park' | 'kill' | 'graduate' | 'activate';

const ACTION: Record<Action, { label: string; verb: string; prompt: string; required: boolean; status?: Exclude<HypothesisStatus, 'draft'> }> = {
  seal: { label: 'Seal the plan', verb: 'Seal', prompt: 'Anything to note as you seal it (optional). After sealing, the plan cannot change.', required: false },
  unseal: { label: 'Look at the held-out period', verb: 'Record and look', prompt: 'Why look now? Every trial after this is marked as run after looking, and that stays on record.', required: true },
  park: { label: 'Park', verb: 'Park', prompt: 'Why park it, and what would bring it back?', required: true, status: 'parked' },
  kill: { label: 'Kill', verb: 'Kill', prompt: 'Which kill criterion was met, or what else ended it?', required: true, status: 'killed' },
  graduate: { label: 'Graduate', verb: 'Graduate', prompt: 'Why it passed. Pick the trial(s) it graduates with below.', required: true, status: 'graduated' },
  activate: { label: 'Reactivate', verb: 'Reactivate', prompt: 'What changed? New trials will count on top of the earlier ones.', required: true, status: 'active' },
};

/** The actions open to a hypothesis in its state. */
export function actionsFor(v: HypothesisView): Action[] {
  const h = v.hypothesis;
  if (!h.sealedAt) return ['seal'];
  const out: Action[] = [];
  if (h.testPeriod && !h.unsealedAt) out.push('unseal');
  if (h.status === 'active') out.push('park', 'kill', 'graduate');
  else out.push('activate');
  return out;
}

const ICON: Record<Action, typeof Lock> = { seal: Lock, unseal: Eye, park: Archive, kill: Skull, graduate: GraduationCap, activate: RotateCcw };

/**
 * The decision bar: seal, look at the held-out period, park, kill, graduate or reactivate, each
 * with its reason written down first. Decisions are kept for good; nothing here can be undone.
 */
export function Decide({
  view,
  busy,
  onAct,
  onDelete,
}: {
  view: HypothesisView;
  busy: boolean;
  onAct: (action: Action, rationale: string, trialIds: string[]) => Promise<boolean>;
  onDelete: () => void;
}) {
  const [open, setOpen] = useState<Action | null>(null);
  const [why, setWhy] = useState('');
  const [cite, setCite] = useState<string[]>([]);
  const h = view.hypothesis;
  const actions = actionsFor(view);
  const canDelete = !h.sealedAt && view.trials.length === 0 && view.decisions.length === 0;
  const best = view.trials.filter((t) => t.sharpe != null && t.alphaId).sort((a, b) => (b.sharpe ?? 0) - (a.sharpe ?? 0)).slice(0, 8);
  const sealBlocked = open === 'seal' && view.missingForSeal.length > 0;
  const spec = open ? ACTION[open] : null;

  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap gap-2">
        {takesTrials(h.status) ? (
          <Button size="sm" variant="fire" onClick={() => simulateUnder(h.id)} title="Open the Workbench with this hypothesis chosen; every simulation there is filed under it">
            <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate under it
          </Button>
        ) : null}
        {actions.map((a) => {
          const Icon = ICON[a];
          return (
            <Button
              key={a}
              size="sm"
              variant={a === 'kill' ? 'danger' : a === 'seal' || a === 'graduate' ? 'accent' : 'outline'}
              aria-expanded={open === a}
              onClick={() => {
                setOpen(open === a ? null : a);
                setWhy('');
                setCite([]);
              }}
            >
              <Icon className="h-3.5 w-3.5" aria-hidden="true" /> {ACTION[a].label}
            </Button>
          );
        })}
        {canDelete ? (
          <Button size="sm" variant="ghost" onClick={onDelete} title="Only an unsealed hypothesis with no trials can be deleted">
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> Delete draft
          </Button>
        ) : null}
      </div>
      {open && spec ? (
        <form
          className="grid gap-3 border border-border bg-s1 p-4"
          onSubmit={async (e) => {
            e.preventDefault();
            if (await onAct(open, why.trim(), cite)) setOpen(null);
          }}
        >
          {sealBlocked ? <Callout tone="gold">Write these on the Plan tab first: {view.missingForSeal.join(', ')}.</Callout> : null}
          {open === 'unseal' ? <Callout tone="gold">Held-out period {h.testPeriod?.replace('..', ' to ')}. Looking is allowed once, on the record; it does not stop you working.</Callout> : null}
          <Textarea value={why} onChange={(e) => setWhy(e.target.value)} rows={2} placeholder={spec.prompt} aria-label="Reason" required={spec.required} />
          {open === 'graduate' && best.length ? (
            <div className="grid gap-1">
              {best.map((t) => (
                <Checkbox
                  key={t.id}
                  className="min-h-8 [&_span]:break-all"
                  checked={cite.includes(t.id)}
                  onChange={(e) => setCite((c) => (e.target.checked ? [...c, t.id] : c.filter((x) => x !== t.id)))}
                  label={`${t.sharpe?.toFixed(2)} · ${t.alphaId} · ${t.expression}`}
                />
              ))}
            </div>
          ) : null}
          <div className="flex flex-wrap justify-end gap-2">
            <Button size="sm" variant="ghost" onClick={() => setOpen(null)}>
              Cancel
            </Button>
            <Button type="submit" size="sm" variant={open === 'kill' ? 'danger' : 'accent'} loading={busy} disabled={sealBlocked || (spec.required && !why.trim())}>
              {spec.verb}
            </Button>
          </div>
        </form>
      ) : null}
    </div>
  );
}

export const STATUS_OF: Partial<Record<Action, Exclude<HypothesisStatus, 'draft'>>> = Object.fromEntries(
  (Object.keys(ACTION) as Action[]).filter((a) => ACTION[a].status).map((a) => [a, ACTION[a].status]),
);
