import { useState } from 'react';
import { Badge, Button, Card, EmptyState } from '@pitwall/ui';
import { Flame, Play } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type OsmosisApplyReport, type OsmosisPlan } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { fmtTime } from '../mission/shared';
import { pct } from './Methods';
import { ReportSummary } from './OsmosisFlow';

/** Saved allocations and their reviewed point changes. */
export function Plans({ plans, onChanged }: { plans: OsmosisPlan[]; onChanged: () => void }) {
  const [report, setReport] = useState<{ id: string; r: OsmosisApplyReport } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  async function run(id: string, dryRun: boolean) {
    setBusy(id);
    try {
      const r = await api.osmosisApply(id, dryRun);
      setReport({ id, r });
      if (!dryRun) {
        if (r.failed.length) toast.error(`${r.failed.length} update(s) failed; apply again to finish`);
        else toast.success(`Verified ${fmtInt(r.totalAfter)} points on BRAIN`);
      }
    } catch (e) {
      setReport(null);
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
      onChanged();
    }
  }
  if (!plans.length) return <EmptyState title="No plans yet" body="Compare the methods for a scope, pick one, and save it as a plan. Plans are dry-run before they are applied." />;
  return (
    <div className="grid gap-3">
      {plans.map((p) => {
        const mine = report?.id === p.id ? report.r : null;
        const partial = !p.review?.verified && Boolean(p.review?.completedWrites || p.review?.interruptedWrite);
        return (
          <Card key={p.id} className="p-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge variant={p.status === 'applied' ? 'success' : p.status === 'draft' ? 'accent' : 'neutral'}>{p.status}</Badge>
                  <span className="text-sm text-hi">{p.method}</span>
                </div>
                <p className="mt-1 text-xs text-lo">
                  {p.params.scope ? `${p.params.scope.region} · D${p.params.scope.delay}${p.params.scope.universe ? ` · ${p.params.scope.universe}` : ''}` : ''} · {p.allocations.length} alphas · lock {p.lockDate} · saved {fmtTime(p.createdAt)}
                  {p.metrics.moved != null ? ` · moves ${pct(p.metrics.moved)}` : ''}
                  {p.metrics.limitedBy ? ` (limited to ${pct(p.metrics.limitedBy)})` : ''}
                </p>
                {p.review?.verified ? <p className="text-xs text-success">Verified on BRAIN · {p.review.completedWrites} point changes</p> : null}
                {partial ? <p className="text-xs text-gold-ink">Unfinished apply · {p.review?.completedWrites} changes recorded. Dry-run again to reconcile live holdings.</p> : null}
              </div>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="outline" loading={busy === p.id && !mine} disabled={busy !== null} onClick={() => run(p.id, true)}>
                  <Play className="h-3.5 w-3.5" aria-hidden="true" /> Dry run
                </Button>
                {p.status === 'draft' ? (
                  <>
                    <Button size="sm" variant="fire" loading={busy === p.id && !!mine} disabled={busy !== null || (!mine?.dryRun && !mine?.failed.length)} title={mine ? undefined : 'Dry-run first'} onClick={() => run(p.id, false)}>
                      <Flame className="h-4 w-4" aria-hidden="true" /> Apply
                    </Button>
                    <Button size="sm" variant="ghost" disabled={busy !== null || partial} onClick={() => api.osmosisDeletePlan(p.id).then(onChanged).catch((e) => toast.error(errorMessage(e)))}>Delete</Button>
                  </>
                ) : null}
              </div>
            </div>
            {mine ? <div className="mt-4 border-t border-border pt-3"><ReportSummary r={mine} /></div> : null}
          </Card>
        );
      })}
      <p className="text-xs text-lo">BRAIN locks allocations weekly (Sunday 23:59 New York time) and uses them from seven days later.</p>
    </div>
  );
}
