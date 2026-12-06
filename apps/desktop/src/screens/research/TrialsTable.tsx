import { useState } from 'react';
import { Badge, cn } from '@pitwall/ui';
import type { LedgerTrial } from '../../ipc';
import { fmtTime } from '../mission/shared';

type Order = 'newest' | 'sharpe';

const STATE_TONE: Record<string, 'success' | 'danger' | 'gold' | 'accent' | 'neutral'> = {
  done: 'success',
  failed: 'danger',
  queued: 'gold',
  running: 'accent',
  sent: 'accent',
  cancelled: 'neutral',
};

const num = (v: number | null, d = 2) => (v == null ? '—' : v.toFixed(d));

/**
 * Trials in a fixed-width table that wraps instead of scrolling sideways: the expression and its
 * settings in one column, the results in narrow ones. With `picked` each row has a checkbox.
 */
export function TrialsTable({ trials, picked, onPick, best }: { trials: LedgerTrial[]; picked?: Set<string>; onPick?: (id: string, on: boolean) => void; best?: string | null }) {
  const [order, setOrder] = useState<Order>('newest');
  const rows = order === 'sharpe' ? [...trials].sort((a, b) => (b.sharpe ?? -Infinity) - (a.sharpe ?? -Infinity)) : trials;
  const selectable = !!picked && !!onPick;
  return (
    <div className="grid gap-2">
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs text-lo">
          {trials.length} trial{trials.length === 1 ? '' : 's'}
          {selectable && picked.size ? ` · ${picked.size} picked` : ''}
        </p>
        <div className="flex gap-1" role="radiogroup" aria-label="Order">
          {(['newest', 'sharpe'] as Order[]).map((o) => (
            <button key={o} type="button" role="radio" aria-checked={order === o} onClick={() => setOrder(o)} className={cn('ah-focus-ring border px-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest', order === o ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-lo hover:border-border-hi')}>
              {o === 'newest' ? 'Newest' : 'Best Sharpe'}
            </button>
          ))}
        </div>
      </div>
      <div className="border border-border">
        <table className="w-full table-fixed border-collapse text-sm">
          <thead className="bg-s2">
            <tr>
              {selectable ? (
                <th className="w-10 border-b border-border px-3 py-2">
                  <input
                    type="checkbox"
                    className="ah-focus-ring h-4 w-4 accent-accent"
                    aria-label="Pick every trial shown"
                    checked={rows.length > 0 && rows.every((t) => picked.has(t.id))}
                    onChange={(e) => rows.forEach((t) => onPick(t.id, e.target.checked))}
                  />
                </th>
              ) : null}
              <th className="border-b border-border px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Trial</th>
              <th className="w-16 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Sharpe</th>
              <th className="hidden w-16 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo sm:table-cell">Fitness</th>
              <th className="hidden w-20 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo md:table-cell">Turnover</th>
              <th className="w-24 border-b border-border px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">State</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((t) => (
              <tr key={t.id} className={cn('border-b border-border align-top last:border-0', best === t.id && 'bg-accent/5')}>
                {selectable ? (
                  <td className="px-3 py-2">
                    <input type="checkbox" className="ah-focus-ring h-4 w-4 accent-accent" aria-label={`Pick ${t.id}`} checked={picked.has(t.id)} onChange={(e) => onPick(t.id, e.target.checked)} />
                  </td>
                ) : null}
                <td className="px-3 py-2">
                  <code className="block break-all font-data text-xs text-hi">{t.expression}</code>
                  <span className="mt-1 block break-words font-data text-[10px] text-lo">
                    {t.settings} · {fmtTime(t.createdAt)}
                    {t.alphaId ? ` · ${t.alphaId}` : ''}
                    {t.label ? ` · ${t.label}` : ''}
                    {t.origin !== 'human' ? ` · ${t.origin}` : ''}
                  </span>
                </td>
                <td className={cn('px-2 py-2 text-right font-data text-xs', best === t.id ? 'text-accent-ink' : 'text-hi')}>{num(t.sharpe)}</td>
                <td className="hidden px-2 py-2 text-right font-data text-xs text-md sm:table-cell">{num(t.fitness)}</td>
                <td className="hidden px-2 py-2 text-right font-data text-xs text-md md:table-cell">{t.turnover == null ? '—' : `${Math.round(t.turnover * 100)}%`}</td>
                <td className="px-3 py-2">
                  <span className="flex flex-wrap gap-1">
                    <Badge variant={STATE_TONE[t.state] ?? 'neutral'}>{t.state}</Badge>
                    {t.postUnseal ? <Badge variant="gold" title="Run after the held-out period was looked at">after look</Badge> : null}
                    {t.filed ? <Badge variant="neutral" title="Ran without a hypothesis and was filed here afterwards">filed</Badge> : null}
                  </span>
                </td>
              </tr>
            ))}
            {rows.length === 0 ? (
              <tr>
                <td colSpan={selectable ? 6 : 5} className="px-3 py-4 text-sm text-lo">
                  No trials.
                </td>
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
    </div>
  );
}
