import { useState } from 'react';
import { Button, cn } from '@pitwall/ui';
import { Copy, ExternalLink, Globe, Send, TrendingDown, Waves } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage } from '../ipc';
import { openAlpha } from '../lib/intent';
import { HIGH_TURNOVER, reworkAlpha } from '../lib/workbenchDraft';
import { Drawer } from './Drawer';
import { SubmitReview } from '../screens/race/SubmitReview';

/** Turnover, returns and drawdown from a campaign candidate's stored metrics (BRAIN's in-sample figures). */
export function metricsOf(metrics: unknown): { turnover: number | null; returns: number | null; drawdown: number | null } {
  const m = (metrics && typeof metrics === 'object' ? metrics : {}) as Record<string, unknown>;
  const n = (k: string) => (typeof m[k] === 'number' && Number.isFinite(m[k]) ? (m[k] as number) : null);
  return { turnover: n('turnover'), returns: n('returns'), drawdown: n('drawdown') };
}

/** Copies text to the clipboard and says so. */
export function copyText(text: string, what: string) {
  if (!navigator.clipboard) {
    toast.error('The clipboard is not available here');
    return;
  }
  navigator.clipboard.writeText(text).then(
    () => toast.success(`Copied ${what}`, { id: 'copy' }),
    () => toast.error(`Could not copy ${what}`, { id: 'copy' }),
  );
}

/**
 * What can be done with an alpha wherever it is listed: copy its id, copy its expression, open it,
 * and submit it. Submit opens the submission review (BRAIN's checks, self and production
 * correlation, robustness), and BRAIN is asked only from there, after your confirmation, once
 * every required item passes: nothing is ever submitted without your click.
 *
 * `passes` marks an alpha whose metrics all pass so far: its Submit button stands out. With its
 * `turnover`, a high one (30% or more) offers a rerun wrapped by the operators that make it trade
 * less; with its `returns` and `drawdown`, a drawdown not below the returns offers one wrapped by
 * what cuts it. Both open the Workbench's rework bench on the alpha.
 */
export function AlphaActions({
  alphaId,
  expression,
  passes,
  open = true,
  submit = true,
  className,
  onSubmitted,
  turnover,
  returns,
  drawdown,
}: {
  alphaId?: string | null;
  expression?: string | null;
  passes?: boolean;
  turnover?: number | null;
  returns?: number | null;
  drawdown?: number | null;
  open?: boolean;
  submit?: boolean;
  className?: string;
  onSubmitted?: () => void;
}) {
  const [reviewing, setReviewing] = useState(false);
  const churns = turnover != null && turnover >= HIGH_TURNOVER;
  const deep = returns != null && drawdown != null && Math.abs(drawdown) >= returns;
  return (
    <span className={cn('inline-flex flex-wrap items-center gap-0.5', className)} onClick={(e) => e.stopPropagation()}>
      {alphaId ? (
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px]" title={`Copy the alpha id ${alphaId}`} aria-label={`Copy alpha id ${alphaId}`} onClick={() => copyText(alphaId, 'the alpha id')}>
          <Copy className="h-3 w-3" aria-hidden="true" /> ID
        </Button>
      ) : null}
      {expression ? (
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px]" title="Copy the expression" aria-label="Copy the expression" onClick={() => copyText(expression, 'the expression')}>
          <Copy className="h-3 w-3" aria-hidden="true" /> Code
        </Button>
      ) : null}
      {alphaId ? (
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px]" title={`Open ${alphaId} on BRAIN's website`} aria-label={`Open ${alphaId} on BRAIN`} onClick={() => api.openInBrain(alphaId).catch((e) => toast.error(errorMessage(e)))}>
          <Globe className="h-3 w-3" aria-hidden="true" /> BRAIN
        </Button>
      ) : null}
      {alphaId && open ? (
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px]" title="Open the alpha" aria-label={`Open alpha ${alphaId}`} onClick={() => openAlpha(alphaId)}>
          <ExternalLink className="h-3 w-3" aria-hidden="true" />
        </Button>
      ) : null}
      {alphaId && churns ? (
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px] text-gold-ink" title={`Turnover ${(turnover! * 100).toFixed(0)}%: rerun it wrapped by the operators that make it trade less (smoothing, holding, a target turnover) and with a longer decay`} onClick={() => reworkAlpha(alphaId, 'turnover')}>
          <Waves className="h-3 w-3" aria-hidden="true" /> Cut turnover
        </Button>
      ) : null}
      {alphaId && deep ? (
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px] text-danger-ink" title={`Drawdown ${(Math.abs(drawdown!) * 100).toFixed(1)}% is not below returns ${(returns! * 100).toFixed(1)}%: rerun it clipped, bounded or smoothed, with a lower truncation or a finer neutralization`} onClick={() => reworkAlpha(alphaId, 'drawdown')}>
          <TrendingDown className="h-3 w-3" aria-hidden="true" /> Cut drawdown
        </Button>
      ) : null}
      {alphaId && submit ? (
        <Button
          size="sm"
          variant={passes ? 'accent' : 'ghost'}
          className="h-6 px-1.5 text-[11px]"
          title={passes ? 'Every metric passes: review the checks, correlations and robustness, then submit' : 'Review the checks, correlations and robustness before submitting'}
          onClick={() => setReviewing(true)}
        >
          <Send className="h-3 w-3" aria-hidden="true" /> Submit
        </Button>
      ) : null}
      {reviewing && alphaId ? (
        <Drawer open title="Submit" subtitle={`${alphaId}: every required check must pass, then you confirm`} onClose={() => setReviewing(false)}>
          <SubmitReview
            alphaId={alphaId}
            onClose={() => setReviewing(false)}
            onSubmitted={() => {
              onSubmitted?.();
            }}
          />
        </Drawer>
      ) : null}
    </span>
  );
}
