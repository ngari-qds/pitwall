import { useMemo, useState } from 'react';
import { Checkbox, Field, Input, NativeSelect, Panel } from '@pitwall/ui';
import { Download, LineChart } from 'lucide-react';
import type { AlphaScope, DataOverview, SyncJob } from '../../ipc';
import { JobButton } from './JobButton';

/**
 * Your submitted alphas (live and decommissioned, over their whole history), fetched by region or
 * for every region at once, with daily PnL for the live ones. Requests are paced well under
 * BRAIN's limits, and everything waits when BRAIN asks it to. Unsubmitted alphas are not fetched:
 * the ones Pitwall simulated are in your records already.
 */
export function FetchAlphas({ data, busy, onRun, open, onOpenChange }: { data: DataOverview; busy: boolean; onRun: (job: SyncJob) => void; open?: boolean; onOpenChange?: (open: boolean) => void }) {
  const [region, setRegion] = useState('');
  const [skipPnl, setSkipPnl] = useState(false);
  const [extras, setExtras] = useState(false);
  const [budget, setBudget] = useState('');
  const [refresh, setRefresh] = useState(false);
  const [limit, setLimit] = useState('');

  const regions = useMemo(() => [...new Set(data.access.map((a) => a.region))], [data.access]);
  const scope: AlphaScope = { region: region || null };
  const job: SyncJob = { job: 'alphas', full: false, scope, set: 'submitted', skipPnl };
  const n = Number(limit);
  const what = region || 'every region';

  return (
    <Panel id="data.fetch" open={open} onOpenChange={onOpenChange} defaultOpen={false} title="Fetch your submitted alphas" eyebrow="By region, or every region at once" summary={what}>
      <div className="grid gap-5">
        <p className="text-xs leading-relaxed text-md">
          Live and decommissioned submitted alphas, over their whole history; the live ones also get daily PnL, which Portfolio works with. Unsubmitted alphas are not fetched: the ones Pitwall simulated are in your records already. Requests are paced, and all of them wait when BRAIN asks to slow down.
        </p>
        <div className="flex flex-wrap items-end gap-x-6 gap-y-3">
          <Field label="Region" className="w-48">
            <NativeSelect value={region} onChange={(e) => setRegion(e.target.value)}>
              <option value="">Every region</option>
              {regions.map((r) => <option key={r}>{r}</option>)}
            </NativeSelect>
          </Field>
          <Checkbox label="Skip daily PnL" checked={skipPnl} onChange={(e) => setSkipPnl(e.target.checked)} />
          <div className="ml-auto w-full sm:w-auto">
            <JobButton job={job} tasks={data.jobs} onRun={onRun} icon={Download} variant="accent" disabled={busy}>
              Fetch submitted alphas · {what}
            </JobButton>
          </div>
        </div>
        <div className="grid gap-3 border-t border-border pt-4 md:grid-cols-[minmax(0,1fr)_auto] md:items-end">
          <div className="flex flex-wrap items-end gap-x-6 gap-y-3">
            <p className="w-full text-xs text-md">Daily PnL alone, for live alphas in {what}: API calls only, never simulations.</p>
            <Checkbox label="Refetch alphas that already have PnL" checked={refresh} onChange={(e) => setRefresh(e.target.checked)} />
            <Checkbox label="Also BRAIN's yearly stats and turnover" checked={extras} onChange={(e) => setExtras(e.target.checked)} />
            <Field label="At most" className="w-28">
              <Input inputMode="numeric" value={limit} onChange={(e) => setLimit(e.target.value.replace(/\D/g, ''))} placeholder="all" />
            </Field>
            <Field label="API calls at most" className="w-32">
              <Input inputMode="numeric" value={budget} onChange={(e) => setBudget(e.target.value.replace(/\D/g, ''))} placeholder="no limit" aria-label="API calls at most" />
            </Field>
          </div>
          <JobButton
            job={{ job: 'pnl', limit: n > 0 ? n : null, alphaIds: [], scope: { region: region || null, status: 'ACTIVE' }, refresh, sets: extras ? ['yearly-stats', 'turnover'] : [], maxRequests: Number(budget) > 0 ? Number(budget) : null }}
            tasks={data.jobs}
            onRun={onRun}
            icon={LineChart}
            disabled={busy || data.alphas === 0}
          >
            Fetch daily PnL
          </JobButton>
        </div>
      </div>
    </Panel>
  );
}
