import { Callout, Panel, StatTile } from '@pitwall/ui';
import type { HypothesisView } from '../../ipc';

const pct = (v: number) => `${Math.round(v * 100)}%`;

/** One sentence on what the deflated Sharpe says about the best result. */
function verdict(deflated: number, attempts: number): { tone: 'success' | 'gold' | 'danger'; text: string } {
  if (deflated >= 0.95) return { tone: 'success', text: `The best result survives the search: after ${attempts} tries it is very unlikely to be luck.` };
  if (deflated >= 0.5) return { tone: 'gold', text: `Promising but not conclusive: after ${attempts} tries the best result beats luck only ${pct(deflated)} of the time.` };
  return { tone: 'danger', text: `The best result looks like the best of ${attempts} unskilled tries. More variants will make this worse, not better.` };
}

/**
 * How much of the hypothesis's best Sharpe survives the search that found it: the Sharpe that luck
 * alone would give the best of this many tries, the deflated Sharpe against it, and the probability
 * of backtest overfitting once enough trials have daily PnL.
 */
export function IntegrityCard({ view }: { view: HypothesisView }) {
  const g = view.integrity;
  const h = view.hypothesis;
  if (!g) {
    return <p className="text-sm text-lo">No trial under this hypothesis has a result yet. The deflated Sharpe appears with the first one, and counts every try made.</p>;
  }
  const v = verdict(g.deflated, g.attempts);
  return (
    <div className="grid gap-4">
      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatTile label="Best Sharpe" value={g.sharpe.toFixed(2)} hint={g.alphaId ?? g.bestTrial} />
        <StatTile label="Luck alone" value={g.luckBenchmark.toFixed(2)} hint={`The best Sharpe expected from ${g.attempts} unskilled tries`} />
        <StatTile label="Deflated Sharpe" value={pct(g.deflated)} tone={g.deflated >= 0.95 ? 'success' : g.deflated < 0.5 ? 'danger' : 'hi'} hint="Probability the best beats luck" />
        <StatTile
          label="Overfitting"
          value={g.pbo == null ? '—' : pct(g.pbo)}
          tone={g.pbo == null ? 'hi' : g.pbo > 0.5 ? 'danger' : g.pbo < 0.2 ? 'success' : 'hi'}
          hint={g.pbo == null ? 'Needs daily PnL for four trials' : `Probability of backtest overfitting (${g.pboSplits} splits)`}
        />
      </div>
      <Callout tone={v.tone}>{v.text}</Callout>
      <div className="grid gap-1 text-xs text-md">
        <p>
          {g.attempts} attempt{g.attempts === 1 ? '' : 's'} reached BRAIN; {g.withResults} returned a result. Failed and abandoned attempts still count: they were tries.
        </p>
        {g.probabilityOfLoss != null ? <p>Chance the in-sample winner loses money out of sample: {pct(g.probabilityOfLoss)}.</p> : null}
        {h.budgetSims != null ? (
          <p className={view.overBudget ? 'text-danger-ink' : undefined}>
            {view.counts.total} of the {h.budgetSims} simulations budgeted before simulating{view.overBudget ? '; past the budget, every extra try is on record as such' : ''}.
          </p>
        ) : null}
        {view.counts.postUnseal ? <p className="text-gold-ink">{view.counts.postUnseal} trial(s) ran after the held-out period was looked at; their held-out years are no longer out of sample.</p> : null}
        <p className="break-all font-data text-[11px] text-lo">Best: {g.expression}</p>
      </div>
      <Panel id="research.assumptions" flat title="Assumptions" summary={g.method === 'dailyPnl' ? 'From daily PnL' : 'Normal returns assumed'} defaultOpen={false}>
        <ul className="grid gap-1 text-xs text-md">
          {g.assumptions.map((a) => (
            <li key={a} className="flex gap-2">
              <span className="text-accent-ink">·</span>
              {a}
            </li>
          ))}
        </ul>
      </Panel>
    </div>
  );
}
