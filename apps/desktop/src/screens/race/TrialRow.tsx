import { useState } from 'react';
import { Badge, Button } from '@pitwall/ui';
import { Lightbulb, Send, X } from 'lucide-react';
import type { ManualTrial } from '../../ipc';
import { Explain } from '../../components/Explain';
import { ExperimentDrawer } from '../../components/ExperimentHistory';
import { AlphaActions } from '../../components/AlphaActions';
import { fmtTime } from '../mission/shared';

const STATE_TONE: Record<string, 'success' | 'danger' | 'gold' | 'accent' | 'neutral'> = {
  done: 'success',
  failed: 'danger',
  cancelled: 'neutral',
  queued: 'gold',
  running: 'accent',
  planned: 'neutral',
};

const num = (v: number | null, digits = 2) => (v === null ? '—' : v.toFixed(digits));

/** One of your simulations: expression, scope, state and, once done, its in-sample numbers. */
export function TrialRow({ trial: t, compact, onReview, onCancel }: { trial: ManualTrial; compact?: boolean; onReview?: () => void; onCancel?: () => void }) {
  const [explaining, setExplaining] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const explainable = !compact && t.state === 'done' && t.kind !== 'SUPER' && !!t.alphaId;
  return (
    <li className="border border-border p-3">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <Badge variant={STATE_TONE[t.state] ?? 'neutral'}>{t.state}</Badge>
            {t.kind === 'SUPER' ? <Badge variant="gold">SuperAlpha</Badge> : null}
            {t.status && t.status !== 'UNSUBMITTED' ? <Badge variant="success">{t.status}</Badge> : null}
            {t.label ? <span className="text-xs text-hi">{t.label}</span> : null}
            <span className="font-data text-[11px] text-lo">
              {t.settings.region} · D{t.settings.delay} · {t.settings.universe} · {t.settings.neutralization} · decay {String(t.settings.decay)}
            </span>
          </div>
          <p className={`mt-1 font-data text-xs text-md ${compact ? 'truncate' : 'whitespace-pre-wrap break-words'}`} title={t.expression}>{compact && t.kind === 'SUPER' ? t.expression.replace('\n', ' · ') : t.expression}</p>
          {t.state === 'done' ? (
            <p className="mt-1 font-data text-xs text-hi">
              Sharpe {num(t.sharpe)} · fitness {num(t.fitness)} · turnover {t.turnover === null ? '—' : `${(t.turnover * 100).toFixed(1)}%`} · returns {t.returns === null ? '—' : `${(t.returns * 100).toFixed(1)}%`}
              {compact ? null : <> · <span className={t.drawdown !== null && t.returns !== null && Math.abs(t.drawdown) >= t.returns ? 'text-danger-ink' : undefined} title={t.drawdown !== null && t.returns !== null && Math.abs(t.drawdown) >= t.returns ? 'The drawdown is not below the returns' : undefined}>drawdown {t.drawdown === null ? '—' : `${(t.drawdown * 100).toFixed(1)}%`}</span> · margin {t.margin === null ? '—' : `${(t.margin * 10000).toFixed(1)}‱`}</>}
            </p>
          ) : null}
          {t.state === 'failed' && t.error?.message ? <p className="mt-1 text-xs text-danger-ink">{t.error.message}</p> : null}
          {compact ? null : <p className="mt-0.5 font-data text-[11px] text-lo">{t.alphaId ?? t.id} · {fmtTime(t.createdAt)}</p>}
        </div>
        <div className="flex flex-wrap items-center gap-1">
          {compact ? null : <Button size="sm" variant="ghost" onClick={() => setHistoryOpen(true)}>Experiment</Button>}
          <AlphaActions alphaId={t.alphaId} expression={t.expression} submit={!onReview && t.state === 'done'} passes={t.state === 'done' && (t.sharpe ?? 0) >= 1.25 && (t.fitness ?? 0) >= 1 && t.returns != null && t.drawdown != null && Math.abs(t.drawdown) < t.returns} turnover={t.state === 'done' && t.kind !== 'SUPER' ? t.turnover : null} returns={t.kind !== 'SUPER' ? t.returns : null} drawdown={t.kind !== 'SUPER' ? t.drawdown : null} />
          {explainable ? (
            <Button size="sm" variant={explaining ? 'accent' : 'ghost'} onClick={() => setExplaining(!explaining)} aria-pressed={explaining} title="Why it came out like this, and what to try">
              <Lightbulb className="h-3.5 w-3.5" aria-hidden="true" /> Explain
            </Button>
          ) : null}
          {onReview && t.alphaId && t.state === 'done' ? (
            <Button size="sm" variant={t.status === 'ACTIVE' ? 'ghost' : 'outline'} onClick={onReview}>
              <Send className="h-3.5 w-3.5" aria-hidden="true" /> {t.status === 'ACTIVE' ? 'Review' : 'Review & submit'}
            </Button>
          ) : null}
          {onCancel && t.state === 'queued' ? (
            <Button size="sm" variant="ghost" onClick={onCancel} aria-label="Cancel this simulation">
              <X className="h-3.5 w-3.5" aria-hidden="true" /> Cancel
            </Button>
          ) : null}
        </div>
      </div>
      {explaining && t.alphaId ? <Explain alphaId={t.alphaId} className="mt-2 border-t border-border pt-2" /> : null}
      {historyOpen ? <ExperimentDrawer reference={t.id} onClose={() => setHistoryOpen(false)} /> : null}
    </li>
  );
}
