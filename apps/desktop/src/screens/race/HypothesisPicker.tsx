import { useCallback, useEffect, useState } from 'react';
import { Button, NativeSelect } from '@pitwall/ui';
import { BookOpen, NotebookPen } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type HypothesisBudget, type HypothesisCard } from '../../ipc';
import { KEYS, openInResearch, takesTrials } from '../../lib/hypothesis';
import { useRemembered } from '../../lib/useRemembered';
import { BudgetBar } from '../research/HypothesisList';

export type HypothesisChoice = ReturnType<typeof useHypothesisChoice>;

/**
 * The hypothesis the Workbench simulates under, remembered between visits. Only drafts and active
 * hypotheses take trials; a choice that was parked or killed since falls back to none.
 */
export function useHypothesisChoice() {
  const [chosen, setChosen] = useRemembered<string | null>(KEYS.workbench, null);
  const [cards, setCards] = useState<HypothesisCard[] | null>(null);
  const [version, setVersion] = useState(0);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(() => {
    api
      .ledgerOverview()
      .then((o) => {
        setCards(o.hypotheses);
        setVersion((v) => v + 1);
      })
      .catch(() => setCards([]));
  }, []);
  useEffect(refresh, [refresh]);

  // The Research screen may choose one ("Simulate under it").
  useEffect(() => {
    const reload = () => {
      try {
        const raw = window.localStorage.getItem(`pw.${KEYS.workbench}`);
        if (raw !== null) setChosen(JSON.parse(raw) as string | null);
      } catch {
        // Keep the current choice.
      }
      refresh();
    };
    window.addEventListener('pw:workbench-hypothesis', reload);
    return () => window.removeEventListener('pw:workbench-hypothesis', reload);
  }, [setChosen, refresh]);

  const open = (cards ?? []).filter((c) => takesTrials(c.hypothesis.status));
  const effective = chosen && open.some((c) => c.hypothesis.id === chosen) ? chosen : null;

  async function scratch() {
    setBusy(true);
    try {
      const v = await api.ledgerScratch();
      setChosen(v.hypothesis.id);
      refresh();
      toast.success(`Simulating under “${v.hypothesis.title}”`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return { cards: open, effective, setChosen, refresh, version, scratch, busy };
}

/** Choose the hypothesis; see its budget and whether its held-out period was looked at. */
export function HypothesisPicker({ choice, budget }: { choice: HypothesisChoice; budget: HypothesisBudget | null }) {
  const b = budget && budget.id === choice.effective ? budget : null;
  const over = b?.budget != null && b.used >= b.budget;
  return (
    <div className="mt-4 grid gap-2 border border-border p-3">
      <div className="flex flex-wrap items-end gap-2">
        <label className="grid min-w-0 flex-1 basis-56 gap-1">
          <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Hypothesis</span>
          <NativeSelect value={choice.effective ?? ''} onChange={(e) => choice.setChosen(e.target.value || null)} aria-label="Hypothesis">
            <option value="">None: the trial waits in the unfiled inbox</option>
            {choice.cards.map((c) => (
              <option key={c.hypothesis.id} value={c.hypothesis.id}>
                {c.hypothesis.title}
                {c.hypothesis.budgetSims != null ? ` · ${c.counts.total}/${c.hypothesis.budgetSims}` : ''}
                {c.hypothesis.sealedAt ? '' : ' · draft'}
              </option>
            ))}
          </NativeSelect>
        </label>
        <Button size="sm" variant="outline" loading={choice.busy} onClick={choice.scratch} title="Start a draft named for today and simulate under it; write the idea down later">
          <NotebookPen className="h-3.5 w-3.5" aria-hidden="true" /> Scratch
        </Button>
        {choice.effective ? (
          <Button size="sm" variant="ghost" onClick={() => openInResearch(choice.effective!)} title="Open it on the Research screen">
            <BookOpen className="h-3.5 w-3.5" aria-hidden="true" /> Open
          </Button>
        ) : null}
      </div>
      {b ? (
        <div className="grid gap-1">
          <BudgetBar used={b.used} budget={b.budget} className="max-w-sm" />
          {!b.sealed ? <p className="text-xs text-md">Not sealed yet: these trials count, but the plan can still change. Seal it in Research for a clean test.</p> : null}
          {b.unsealed ? <p className="text-xs text-gold-ink">Its held-out period was looked at; new trials are marked as run after looking.</p> : null}
          {over ? <p className="text-xs text-danger-ink">The budget written before simulating is spent; more tries are allowed and recorded as over budget.</p> : null}
        </div>
      ) : !choice.effective ? (
        <p className="text-xs text-lo">Without a hypothesis the trial still counts in its family; file it under one later from Research.</p>
      ) : null}
    </div>
  );
}
