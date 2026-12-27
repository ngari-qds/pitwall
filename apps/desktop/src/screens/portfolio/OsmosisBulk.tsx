import { useState } from 'react';
import { Badge, Button, Card, Checkbox } from '@pitwall/ui';
import { Layers, Scale } from 'lucide-react';
import { api, errorMessage, type OsmosisApplyReport, type OsmosisOptions, type OsmosisScope } from '../../ipc';
import { Drawer } from '../../components/Drawer';
import { fmtInt } from '../../lib/format';

type Row = {
  label: string;
  eligible: number;
  missing: number;
  count: number;
  planId?: string;
  report?: OsmosisApplyReport;
  issue?: string;
  attempted?: boolean;
};

export function OsmosisBulk({ open, scopes, options, onClose, onChanged }: {
  open: boolean; scopes: OsmosisScope[]; options: OsmosisOptions; onClose: () => void; onChanged: () => void;
}) {
  const [rows, setRows] = useState<Row[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [busy, setBusy] = useState<'preview' | 'apply' | null>(null);
  const [confirm, setConfirm] = useState(false);
  const ready = rows.filter((row) => row.planId && row.report?.dryRun && !row.issue);
  const targets = ready.filter((row) => selected.includes(row.label));

  async function preview() {
    setBusy('preview');
    setRows([]);
    setSelected([]);
    setConfirm(false);
    const settings = { ...options, constraints: { ...options.constraints, maxAlphas: null } };
    try {
      for (const scope of scopes) {
        const row: Row = { label: scope.label, eligible: 0, missing: 0, count: 0 };
        try {
          const { comparison } = await api.osmosisCompare(scope.scope, settings, false);
          const index = comparison.recommended;
          const result = index == null ? null : comparison.results[index];
          row.eligible = comparison.novemberScreen?.eligible ?? 0;
          row.missing = comparison.missingPnl.length;
          row.count = result?.allocation?.points.length ?? 0;
          if (index == null || !row.count) {
            row.issue = comparison.results[0]?.error ?? 'No allocation meets this scope’s requirements.';
          } else {
            row.planId = await api.osmosisSavePlan(scope.scope, index, settings);
            row.report = await api.osmosisApply(row.planId, true);
            if (!row.report.refreshed || row.report.totalAfter !== 100_000 || row.report.failed.length) {
              row.issue = row.report.failed[0]?.[1] ?? 'Could not verify the dry run for this scope.';
            }
          }
        } catch (error) {
          row.issue = errorMessage(error);
        }
        setRows((current) => [...current, row]);
      }
    } finally {
      setBusy(null);
    }
  }

  async function applySelected(batch = targets) {
    setBusy('apply');
    setConfirm(false);
    try {
      for (const row of batch) {
        let next: Row;
        try {
          const report = await api.osmosisApply(row.planId!, false);
          next = { ...row, attempted: true, report, issue: report.verified ? undefined : report.failed[0]?.[1] ?? 'BRAIN did not verify the final allocation.' };
        } catch (error) {
          next = { ...row, attempted: true, issue: errorMessage(error) };
        }
        setRows((current) => current.map((entry) => entry.label === row.label ? next : entry));
        setSelected((current) => current.filter((label) => label !== row.label));
      }
    } finally {
      setBusy(null);
      onChanged();
    }
  }

  return <Drawer open={open} wide title="Allocate by scope" subtitle="Review and apply a separate 100,000-point allocation for each region and delay" onClose={() => { if (!busy) onClose(); }}
    footer={<div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-xs text-md">{targets.length} selected · {targets.reduce((sum, row) => sum + (row.report?.changes.length ?? 0), 0)} alpha changes</span>
      <Button size="sm" variant="fire" loading={busy === 'apply'} disabled={!!busy || !targets.length} onClick={() => confirm ? void applySelected() : setConfirm(true)}>
        {confirm ? `Confirm BRAIN allocation for ${targets.length} scopes` : 'Apply selected scopes'}
      </Button>
    </div>}>
    <div className="grid gap-3">
      <div className="grid grid-cols-3 gap-2">
        {[[scopes.length, 'Scopes'], [ready.length, 'Ready'], [rows.filter((r) => r.report?.verified).length, 'Verified on BRAIN']].map(([count, label]) =>
          <Card flat key={label} className="grid gap-1 p-2"><span className="text-xs text-lo">{label}</span><strong className="font-data text-lg text-hi">{count}</strong></Card>)}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button size="sm" variant="accent" disabled={!!busy || !scopes.length} loading={busy === 'preview'} onClick={() => void preview()}><Scale className="h-4 w-4" /> Dry-run all scopes</Button>
        <Button size="sm" variant="outline" disabled={!!busy || !ready.length} onClick={() => { setSelected(ready.map((row) => row.label)); setConfirm(false); }}><Layers className="h-4 w-4" /> Select all valid scopes</Button>
      </div>
      {rows.map((row) => <Card flat key={row.label} className="grid gap-2 p-2">
        <div className="flex flex-wrap items-center gap-2">
          <Checkbox label={row.label} className="min-h-0 font-semibold" disabled={!!busy || !ready.includes(row)} checked={selected.includes(row.label)}
            onChange={(event) => { setConfirm(false); setSelected((current) => event.target.checked ? [...current, row.label] : current.filter((label) => label !== row.label)); }} />
          <Badge variant={row.issue ? 'gold' : row.report?.verified ? 'success' : 'accent'}>{row.issue ? 'Needs review' : row.report?.verified ? 'Applied' : 'Ready'}</Badge>
          <span className="ml-auto text-xs text-lo">{row.count} proposed · {row.eligible} OS eligible · {row.missing} missing PnL</span>
        </div>
        {row.issue ? <p className="text-xs text-gold-ink">{row.issue}</p> : null}
        {row.attempted && row.issue ? <Button size="sm" variant="outline" className="justify-self-start" disabled={!!busy} onClick={() => void applySelected([row])}>Resume reviewed plan</Button> : null}
        {row.report?.changes.length ? <details className="text-xs text-md">
          <summary className="cursor-pointer">{row.report.changes.length} changes · {fmtInt(row.report.totalAfter)} points</summary>
          <div className="mt-1 grid max-h-40 gap-1 overflow-auto font-data">
            {row.report.changes.map(([id, from, to]) => <div key={id} className="flex justify-between"><span>{id}</span><span>{fmtInt(from)} → {fmtInt(to)}</span></div>)}
          </div>
        </details> : null}
      </Card>)}
    </div>
  </Drawer>;
}
