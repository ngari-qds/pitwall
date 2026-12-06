import { useState } from 'react';
import { Badge, Button, Input, cn } from '@pitwall/ui';
import { Eye, Inbox, Lock, NotebookPen, Plus } from 'lucide-react';
import type { HypothesisCard, HypothesisStatus } from '../../ipc';
import { STATUS_TONE, UNFILED } from '../../lib/hypothesis';
import { useRemembered } from '../../lib/useRemembered';

type Filter = 'open' | 'all' | HypothesisStatus;

const FILTERS: { value: Filter; label: string }[] = [
  { value: 'open', label: 'Open' },
  { value: 'all', label: 'All' },
  { value: 'parked', label: 'Parked' },
  { value: 'killed', label: 'Killed' },
  { value: 'graduated', label: 'Graduated' },
];

const matches = (f: Filter, s: HypothesisStatus) => (f === 'all' ? true : f === 'open' ? s === 'draft' || s === 'active' : s === f);

/** Simulations used against the budget, as a thin bar. */
export function BudgetBar({ used, budget, className }: { used: number; budget: number | null; className?: string }) {
  if (budget == null) return <span className={cn('font-data text-[10px] text-lo', className)}>{used} tr{used === 1 ? 'y' : 'ies'} · no budget</span>;
  const over = used > budget;
  return (
    <span className={cn('flex items-center gap-2', className)} title={over ? `${used - budget} over the budget written before simulating` : `${budget - used} left of the budget written before simulating`}>
      <span className="block h-1 flex-1 bg-s2" aria-hidden="true">
        <span className={cn('block h-full', over ? 'bg-danger' : used / budget > 0.8 ? 'bg-gold' : 'bg-accent')} style={{ width: `${Math.min(100, (used / budget) * 100)}%` }} />
      </span>
      <span className={cn('font-data text-[10px]', over ? 'text-danger-ink' : 'text-lo')}>
        {used}/{budget}
      </span>
    </span>
  );
}

/**
 * Every hypothesis as a small card, newest activity first, with the unfiled trials on top. Open
 * ones (drafts and active) show by default; parked, killed and graduated ones are a click away.
 */
export function HypothesisList({
  cards,
  unfiled,
  selected,
  onSelect,
  onNew,
  onScratch,
  busy,
}: {
  cards: HypothesisCard[];
  unfiled: number;
  selected: string | null;
  onSelect: (id: string) => void;
  onNew: () => void;
  onScratch: () => void;
  busy: boolean;
}) {
  const [filter, setFilter] = useRemembered<Filter>('research.filter', 'open');
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const shown = cards.filter((c) => matches(filter, c.hypothesis.status) && (!q || `${c.hypothesis.title} ${c.hypothesis.idea}`.toLowerCase().includes(q)));
  const count = (f: Filter) => cards.filter((c) => matches(f, c.hypothesis.status)).length;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 flex-wrap gap-2">
        <Button size="sm" variant="accent" onClick={onNew}>
          <Plus className="h-3.5 w-3.5" aria-hidden="true" /> New hypothesis
        </Button>
        <Button size="sm" variant="outline" loading={busy} onClick={onScratch} title="A draft named for today, for an idea not yet written down; its trials still count">
          <NotebookPen className="h-3.5 w-3.5" aria-hidden="true" /> Scratch
        </Button>
      </div>

      <button
        type="button"
        onClick={() => onSelect(UNFILED)}
        className={cn('ah-focus-ring flex shrink-0 items-center justify-between gap-2 border p-3 text-left', selected === UNFILED ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
      >
        <span className="flex items-center gap-2 text-sm text-hi">
          <Inbox className="h-4 w-4 text-lo" aria-hidden="true" /> Unfiled trials
        </span>
        <Badge variant={unfiled ? 'gold' : 'neutral'}>{unfiled}</Badge>
      </button>

      <div className="flex shrink-0 flex-wrap gap-1" role="radiogroup" aria-label="Which hypotheses">
        {FILTERS.map((f) => (
          <button
            key={f.value}
            type="button"
            role="radio"
            aria-checked={filter === f.value}
            onClick={() => setFilter(f.value)}
            className={cn('ah-focus-ring border px-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest', filter === f.value ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-lo hover:border-border-hi')}
          >
            {f.label} {count(f.value)}
          </button>
        ))}
      </div>
      {cards.length > 6 ? <Input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search hypotheses" aria-label="Search hypotheses" /> : null}

      <ul className="grid min-h-0 flex-1 content-start gap-2 overflow-y-auto pr-1">
        {shown.map((c) => {
          const h = c.hypothesis;
          return (
            <li key={h.id}>
              <button
                type="button"
                onClick={() => onSelect(h.id)}
                className={cn('ah-focus-ring grid w-full gap-1.5 border p-3 text-left', selected === h.id ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
              >
                <span className="flex items-start justify-between gap-2">
                  <span className="min-w-0 break-words text-sm text-hi">{h.title}</span>
                  <Badge variant={STATUS_TONE[h.status]}>{h.status}</Badge>
                </span>
                <BudgetBar used={c.counts.total} budget={h.budgetSims} />
                <span className="flex flex-wrap items-center gap-x-3 gap-y-1 font-data text-[10px] text-lo">
                  {h.sealedAt ? (
                    <span className="inline-flex items-center gap-1" title="The plan was sealed before simulating">
                      <Lock className="h-3 w-3" aria-hidden="true" /> sealed
                    </span>
                  ) : (
                    <span>not sealed</span>
                  )}
                  {h.unsealedAt ? (
                    <span className="inline-flex items-center gap-1 text-gold-ink" title="The held-out period has been looked at">
                      <Eye className="h-3 w-3" aria-hidden="true" /> held-out seen
                    </span>
                  ) : null}
                  {c.bestSharpe != null ? <span>best {c.bestSharpe.toFixed(2)}</span> : null}
                </span>
              </button>
            </li>
          );
        })}
        {shown.length === 0 ? <li className="text-sm text-lo">{cards.length ? 'None here.' : 'No hypotheses yet. Write one before simulating, or start a scratch one.'}</li> : null}
      </ul>
    </div>
  );
}
