import { useState } from 'react';
import { Badge, Button, Callout, Card, EmptyState, KeyValue, Panel } from '@pitwall/ui';
import { CircleSlash, Flame, Play } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type OsmosisApplyReport, type OsmosisPlan } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { fmtTime } from '../mission/shared';
import { pct } from './Methods';

/**
 * Saved plans. A dry run re-reads the scope's points from BRAIN and shows the two steps applying
 * takes, the way Osmosis works: every alpha holding points is set to None first, then each alpha in
 * the plan is set to its points. Apply is offered after a dry run.
 */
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
        else toast.success(`Cleared ${r.cleared} alpha(s), then set ${r.set} on BRAIN`);
        onChanged();
      }
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }
  if (!plans.length) return <EmptyState title="No plans yet" body="Compare the methods for a scope, pick one, and save it as a plan. Plans are dry-run before they are applied." />;
  return (
    <div className="grid gap-3">
      {plans.map((p) => {
        const mine = report?.id === p.id ? report.r : null;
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
              </div>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="outline" loading={busy === p.id && !mine} disabled={busy !== null} onClick={() => run(p.id, true)}>
                  <Play className="h-3.5 w-3.5" aria-hidden="true" /> Dry run
                </Button>
                {p.status === 'draft' ? (
                  <>
                    <Button size="sm" variant="fire" loading={busy === p.id && !!mine} disabled={busy !== null || !mine?.dryRun} title={mine ? undefined : 'Dry-run first'} onClick={() => run(p.id, false)}>
                      <Flame className="h-4 w-4" aria-hidden="true" /> Apply
                    </Button>
                    <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => api.osmosisDeletePlan(p.id).then(onChanged).catch((e) => toast.error(errorMessage(e)))}>Delete</Button>
                  </>
                ) : null}
              </div>
            </div>
            {mine ? <ApplySteps r={mine} /> : null}
          </Card>
        );
      })}
      <p className="text-xs text-lo">BRAIN locks allocations weekly (Sunday 23:59 New York time) and uses them from seven days later.</p>
    </div>
  );
}

function ApplySteps({ r }: { r: OsmosisApplyReport }) {
  const held = r.holding.reduce((n, [, p]) => n + p, 0);
  return (
    <div className="mt-4 grid gap-3 border-t border-border pt-3">
      {!r.refreshed ? <Callout tone="gold">Could not re-read the scope's points from BRAIN; this uses your last fetch.</Callout> : null}
      <KeyValue
        items={[
          { label: 'Holding points now', value: `${r.holding.length} alpha(s) · ${fmtInt(held)} points${r.refreshed ? ' (read from BRAIN just now)' : ''}` },
          { label: 'Changes', value: `${r.changes.length} change${r.changes.length === 1 ? '' : 's'} · ${r.unchanged} unchanged · ${r.othersHolding.length} outside the plan`, tone: r.changes.length ? 'hi' : 'lo' },
          { label: 'Afterwards', value: `${fmtInt(r.totalAfter)} points`, tone: r.totalAfter === 100_000 ? 'success' : 'gold' },
          ...(r.dryRun ? [] : [{ label: 'Done', value: `${r.cleared} cleared, then ${r.set} set${r.failed.length ? ` · ${r.failed.length} failed` : ''}`, tone: (r.failed.length ? 'danger' : 'success') as 'danger' | 'success' }]),
        ]}
      />
      <Panel id="portfolio.apply.clear" flat defaultOpen={false} title={<span className="inline-flex items-center gap-2"><CircleSlash className="h-4 w-4" aria-hidden="true" /> Step 1 · set to None</span>} summary={`${r.holding.length} alpha(s) holding ${fmtInt(held)} points`}>
        {r.holding.length === 0 ? (
          <p className="text-xs text-md">No alpha in this scope holds points; nothing to clear.</p>
        ) : (
          <ul className="grid max-h-48 gap-x-10 gap-y-0.5 overflow-y-auto text-xs sm:grid-cols-2">
            {r.holding.map(([id, p]) => (
              <li key={id} className="flex justify-between gap-2 font-data">
                <span className="truncate text-hi">{id}</span>
                <span className="text-lo">{fmtInt(p)} → None{r.othersHolding.some(([x]) => x === id) ? ' (stays)' : ''}</span>
              </li>
            ))}
          </ul>
        )}
      </Panel>
      <Panel id="portfolio.apply.set" flat defaultOpen={r.changes.length <= 30} title={<span className="inline-flex items-center gap-2"><Flame className="h-4 w-4" aria-hidden="true" /> Step 2 · set the plan</span>} summary={`${r.changes.length + r.unchanged} alpha(s) · ${r.changes.length} differ from now`}>
        <ul className="grid max-h-56 gap-x-10 gap-y-0.5 overflow-y-auto text-xs sm:grid-cols-2">
          {r.changes.map(([id, before, after]) => (
            <li key={id} className="flex justify-between gap-2 font-data">
              <span className="truncate text-hi">{id}</span>
              <span>
                <span className="text-lo">{fmtInt(before)} → </span>
                <span className={after > before ? 'text-success-ink' : 'text-danger-ink'}>{fmtInt(after)}</span>
              </span>
            </li>
          ))}
        </ul>
        {r.unchanged ? <p className="mt-2 text-xs text-lo">{r.unchanged} alpha(s) are set back to the points they hold now.</p> : null}
      </Panel>
      {r.failed.map(([id, e]) => <p key={id} className="break-words text-xs text-danger-ink">{id}: {e}</p>)}
    </div>
  );
}
