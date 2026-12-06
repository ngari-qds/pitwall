import { useState } from 'react';
import { Card, Checkbox } from '@pitwall/ui';
import { Database, Download, Filter, KeyRound, LineChart, ListRestart, RefreshCw } from 'lucide-react';
import type { DataOverview, SyncJob } from '../../ipc';
import { JobButton } from './JobButton';

/**
 * Every sync in one compact card: what the account may use, the catalog, your alphas and their PnL.
 * Each button shows what its last task did; clicking one whose task is already queued or running
 * shows that task instead of queuing another.
 */
export function ActionPanel({ data, onRun, onCustomize, busy }: { data: DataOverview; onRun: (job: SyncJob) => void; onCustomize: () => void; busy: boolean }) {
  const [fields, setFields] = useState(true);
  const tasks = data.jobs;
  const noAccess = !data.accessFetchedAt;
  const column = 'grid min-w-0 content-start gap-3';
  const heading = 'font-body text-[10px] font-semibold uppercase tracking-widest text-lo';
  return (
    <Card className="p-5">
      <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">
        <span className="font-display text-lg tracking-wide text-hi">Sync</span> · each runs in the background, resumes after a restart, and shows its last run
      </p>
      <div className="mt-3 grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <section className={column} aria-label="Account">
          <p className={heading}>Account</p>
          <JobButton job={{ job: 'access' }} tasks={tasks} onRun={onRun} icon={KeyRound} disabled={busy} hint="Regions, delays, universes and settings this account may use">
            What this account may use
          </JobButton>
        </section>
        <section className={column} aria-label="Catalog">
          <p className={heading}>Catalog</p>
          <JobButton job={{ job: 'catalog', scopes: [], fields, mode: { kind: 'missing' }, datasets: [] }} tasks={tasks} onRun={onRun} icon={Database} disabled={busy || noAccess} hint="Scopes without a catalog yet">
            Missing scopes
          </JobButton>
          <JobButton job={{ job: 'catalog', scopes: [], fields, mode: { kind: 'stale', days: 30 }, datasets: [] }} tasks={tasks} onRun={onRun} icon={RefreshCw} variant="ghost" disabled={busy || noAccess} hint="Scopes fetched more than 30 days ago">
            Older than 30 days
          </JobButton>
          <Checkbox label="With data fields" checked={fields} onChange={(e) => setFields(e.target.checked)} />
        </section>
        <section className={column} aria-label="Alphas">
          <p className={heading}>Alphas</p>
          <JobButton job={{ job: 'alphas', full: false, scope: {}, set: 'submitted' }} tasks={tasks} onRun={onRun} icon={Download} variant="accent" disabled={busy} hint="Every region: live and decommissioned; live ones with daily PnL, as Portfolio needs them">
            Submitted alphas
          </JobButton>
          <button type="button" onClick={onCustomize} className="ah-focus-ring flex items-center gap-1.5 self-start text-xs text-accent-ink underline-offset-2 hover:underline">
            <Filter className="h-3.5 w-3.5" aria-hidden="true" /> One region only…
          </button>
        </section>
        <section className={column} aria-label="Daily PnL">
          <p className={heading}>Daily PnL</p>
          <JobButton job={{ job: 'pnl', limit: null, alphaIds: [], scope: {}, refresh: false }} tasks={tasks} onRun={onRun} icon={LineChart} disabled={busy || data.alphas === 0} hint="Alphas in the warehouse without PnL">
            Missing PnL
          </JobButton>
          <JobButton job={{ job: 'pnl', limit: null, alphaIds: [], scope: { status: 'ACTIVE' }, refresh: false, staleDays: 2 }} tasks={tasks} onRun={onRun} icon={ListRestart} variant="ghost" disabled={busy || data.alphas === 0} hint="Live alphas whose PnL is more than two days old">
            Refresh live alphas
          </JobButton>
        </section>
      </div>
    </Card>
  );
}
