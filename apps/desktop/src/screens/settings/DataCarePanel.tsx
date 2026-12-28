import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Checkbox, Input, KeyValue, NativeSelect, Skeleton, cn } from '@pitwall/ui';
import { ArchiveRestore, DatabaseBackup, Download, FolderInput, FolderOpen, RotateCcw, RotateCw, Trash2 } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type AppInfo, type BackupInfo, type BackupPolicy, type CleanupPolicy, type CleanupView, type DataCare, type Exported, type ExportFormat, type ExportKind, type MoveReport } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';

const KIND: Record<BackupInfo['kind'], { label: string; variant: 'accent' | 'neutral' | 'gold' }> = {
  manual: { label: 'yours', variant: 'accent' },
  auto: { label: 'automatic', variant: 'neutral' },
  beforeRestore: { label: 'undo point', variant: 'gold' },
  safety: { label: 'before a reset', variant: 'gold' },
};

const EXPORTS: { value: ExportKind; label: string }[] = [
  { value: 'alphas', label: 'Alphas with metrics' },
  { value: 'trials', label: 'Trials with results' },
  { value: 'hypotheses', label: 'Hypotheses' },
  { value: 'decisions', label: 'Decisions' },
  { value: 'pnl', label: 'Daily PnL' },
];
const FORMATS: { value: ExportFormat; label: string }[] = [
  { value: 'csv', label: 'CSV' },
  { value: 'json', label: 'JSON' },
  { value: 'jsonl', label: 'JSON lines' },
];

function size(bytes: number) {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(2)} GB`;
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1e3))} kB`;
}

function when(ms: number) {
  return new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

/**
 * Data care: where your records live, a warning when a sync service copies that folder, backups
 * now or daily, and a restore that first snapshots the current state, so it can be undone.
 */
export function DataCarePanel({ info }: { info: AppInfo | null }) {
  const [section, setSection] = useState<'backups' | 'storage' | 'cleanup'>('backups');
  const [backupPage, setBackupPage] = useState(0);
  const [care, setCare] = useState<DataCare | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [cleanup, setCleanup] = useState<CleanupView | null>(null);
  const [confirmSimulationDelete, setConfirmSimulationDelete] = useState(false);
  const [what, setWhat] = useRemembered<ExportKind>('settings.export.what', 'alphas');
  const [format, setFormat] = useRemembered<ExportFormat>('settings.export.format', 'csv');
  const [exported, setExported] = useState<Exported | null>(null);
  const [moveTo, setMoveTo] = useState('');
  const [moving, setMoving] = useState(false);
  const [moved, setMoved] = useState<MoveReport | null>(null);
  const [wiping, setWiping] = useState(false);
  const [wipeId, setWipeId] = useState('');
  const [resetting, setResetting] = useState(false);
  const [resetWord, setResetWord] = useState('');
  const [forgetAi, setForgetAi] = useState(false);

  const load = useCallback(() => {
    api
      .dataCare()
      .then((c) => {
        setCare(c);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, []);
  useEffect(load, [load]);
  useEffect(() => {
    api.cleanupGet().then(setCleanup).catch(() => setCleanup(null));
  }, []);

  async function setCleanupPolicy(p: CleanupPolicy) {
    try {
      setCleanup(await api.cleanupSet(p));
    } catch (e) {
      toast.error(errorMessage(e), { id: 'cleanup' });
    }
  }

  async function cleanNow() {
    setBusy('cleanup');
    try {
      const r = await api.cleanupNow();
      toast.success(`Cleaned up ${r.alphas.toLocaleString()} unpromising alpha(s) and old logs; their trials stay, so nothing is simulated twice.`, { id: 'cleanup' });
      setCleanup(await api.cleanupGet());
      load();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'cleanup' });
    } finally {
      setBusy(null);
    }
  }

  async function deleteSimulations() {
    setBusy('local-simulations');
    try {
      const count = await api.deleteLocalSimulations();
      setConfirmSimulationDelete(false);
      setCleanup((current) => current && { ...current, unpromising: 0, localSimulations: 0 });
      toast.success(`Deleted ${count.toLocaleString()} local simulation results.`);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function setPolicy(p: BackupPolicy) {
    try {
      const saved = await api.backupPolicySet(p);
      toast.success(saved.every === 'off' ? 'Automatic backups off' : `Automatic backups ${saved.every === 'day' ? 'daily' : 'weekly'}, the newest ${saved.keep} kept`, { id: 'backup-policy' });
      load();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'backup-policy' });
    }
  }

  async function remove(name: string) {
    setBusy(name);
    try {
      await api.backupDelete(name);
      toast.success('Backup deleted', { id: 'backup-delete' });
      setDeleting(null);
      load();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'backup-delete' });
    } finally {
      setBusy(null);
    }
  }

  async function backUp() {
    setBusy('backup');
    try {
      const b = await api.backupNow();
      toast.success(`Backed up: ${b.name} (${size(b.bytes)})`);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function restore(name: string) {
    setBusy(name);
    try {
      const undo = await api.backupRestore(name);
      toast.success(`Restored ${name}. The state before is kept as ${undo.name}: restore it to undo.`, { duration: 8000 });
      setConfirm(null);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function exportNow() {
    setBusy('export');
    try {
      const x = await api.exportData(what, format);
      setExported(x);
      toast.success(`Exported ${x.rows.toLocaleString()} row(s) of ${x.what}.`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function move() {
    setBusy('move');
    try {
      const r = await api.dataMove(moveTo);
      setMoved(r);
      setMoving(false);
      toast.success(`Copied to ${r.to}. Restart to use it.`, { duration: 8000 });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function wipe() {
    setBusy('wipe');
    try {
      const w = await api.accountWipe(wipeId);
      toast.success(`Removed ${w.account}'s data from this computer (${size(w.bytes)}).`, { duration: 8000 });
      // The window follows the signed-out session.
      await api.signOut(true).catch(() => undefined);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function resetAll() {
    setBusy('reset');
    try {
      const r = await api.dataReset(resetWord, forgetAi);
      toast.success(`Reset: ${r.database.rows.toLocaleString()} record(s) and ${r.files} file(s) of backups and exports (${size(r.bytes)}) removed. You are still signed in; start from the Data screen.`, { duration: 9000 });
      setResetting(false);
      setResetWord('');
      setForgetAi(false);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  function reveal(path: string) {
    api.revealFile(path).catch((e) => toast.error(errorMessage(e)));
  }

  const facts = (
    <KeyValue
      items={[
        { label: 'Version', value: info?.version ?? '…' },
        { label: 'Mode', value: info?.preview ? 'browser preview' : 'desktop', tone: info?.preview ? 'gold' : 'hi' },
        { label: 'Database', value: care ? size(care.databaseBytes) : '…' },
        { label: 'Backups on disk', value: care ? `${care.backups.length} · ${size(care.backupsBytes)}` : '…' },
      ]}
    />
  );
  const policy = care?.policy;
  const policyRow = policy ? (
    <div className="flex flex-wrap items-center gap-2 text-xs">
      <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Automatic backups</span>
      <NativeSelect className="h-8 min-h-8 w-auto py-0 text-xs" value={policy.every} onChange={(e) => setPolicy({ ...policy, every: e.target.value as BackupPolicy['every'] })} aria-label="How often">
        <option value="off">Off</option>
        <option value="day">Daily</option>
        <option value="week">Weekly</option>
      </NativeSelect>
      <span className="text-lo">keep the newest</span>
      <NativeSelect className="h-8 min-h-8 w-auto py-0 text-xs" value={String(policy.keep)} disabled={policy.every === 'off'} onChange={(e) => setPolicy({ ...policy, keep: Number(e.target.value) })} aria-label="How many to keep">
        {[1, 2, 3, 5, 7, 10].map((n) => <option key={n} value={n}>{n}</option>)}
      </NativeSelect>
      <span className="basis-full text-[11px] text-lo">Each backup is a full copy of the database. Pitwall keeps only its last two snapshots before a reset or a restore; backups you take yourself stay until you delete them.</span>
    </div>
  ) : null;
  const cp = cleanup?.policy;
  const cleanupRow = cp ? (
    <div className="grid gap-2 border-t border-border pt-3 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Daily clean-up</span>
        <NativeSelect className="h-8 min-h-8 w-auto py-0 text-xs" value={cp.enabled ? 'on' : 'off'} onChange={(e) => setCleanupPolicy({ ...cp, enabled: e.target.value === 'on' })} aria-label="Daily clean-up">
          <option value="on">On</option>
          <option value="off">Off</option>
        </NativeSelect>
        <span className="text-lo">unsubmitted alphas with |Sharpe| below</span>
        <NativeSelect className="h-8 min-h-8 w-auto py-0 text-xs" value={String(cp.minSharpe)} onChange={(e) => setCleanupPolicy({ ...cp, minSharpe: Number(e.target.value) })} aria-label="Minimum Sharpe kept whole">
          {[0.5, 0.8, 1, 1.25, 1.5, 2].map((n) => <option key={n} value={n}>{n}</option>)}
        </NativeSelect>
        <span className="text-lo">older than</span>
        <NativeSelect className="h-8 min-h-8 w-auto py-0 text-xs" value={String(cp.olderThanDays)} onChange={(e) => setCleanupPolicy({ ...cp, olderThanDays: Number(e.target.value) })} aria-label="Older than days">
          {[1, 3, 7, 14, 30].map((n) => <option key={n} value={n}>{n} day{n === 1 ? '' : 's'}</option>)}
        </NativeSelect>
        <Button size="sm" variant="ghost" loading={busy === 'cleanup'} disabled={busy !== null || !cleanup?.unpromising} onClick={cleanNow} title="Run the clean-up now">
          Clean {cleanup?.unpromising ? cleanup.unpromising.toLocaleString() : 'nothing'} now
        </Button>
      </div>
      <span className="text-[11px] text-lo">
        Removes their daily PnL, record sets, checks and correlations, and logs older than two weeks. Each alpha keeps its statistics and its trial, so nothing is simulated twice and the research ledger stays right.
        {cleanup?.last ? ` Last: ${when(cleanup.last.at)}, ${cleanup.last.alphas.toLocaleString()} alpha(s).` : ''}
      </span>
    </div>
  ) : null;

  const page = Math.min(backupPage, Math.max(0, Math.ceil((care?.backups.length ?? 0) / 5) - 1));
  return (
    <div className="grid min-w-0 gap-2">
      <div className="border border-border bg-s1 p-3">{facts}</div>
      <div className="flex flex-wrap gap-1" role="group" aria-label="Data care sections">
        {(['backups', 'storage', 'cleanup'] as const).map((key) => <Button key={key} size="sm" variant={section === key ? 'accent' : 'outline'} aria-pressed={section === key} onClick={() => setSection(key)}>
          {key === 'backups' ? 'Backups' : key === 'storage' ? 'Storage & export' : 'Clean-up & reset'}
        </Button>)}
      </div>
      {section === 'cleanup' ? <div className="grid min-w-0 items-start gap-2 xl:grid-cols-2">
        <div className="grid gap-3 border border-border bg-s1 p-3">{cleanupRow}
        {cleanup ? (
          <div className="grid gap-2 border-t border-line pt-3">
            <p className="text-sm font-medium text-hi">Local simulation results</p>
            <p className="text-xs text-md">
              {cleanup.localSimulations.toLocaleString()} unsubmitted results on this device. Submitted alphas, BRAIN records, and the local trial history are preserved.
            </p>
            <div className="flex flex-wrap gap-2">
              {confirmSimulationDelete ? (
                <>
                  <Button size="sm" variant="danger" loading={busy === 'local-simulations'} disabled={busy !== null} onClick={deleteSimulations}>Permanently delete all local results</Button>
                  <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => setConfirmSimulationDelete(false)}>Cancel</Button>
                </>
              ) : (
                <Button size="sm" variant="outline" disabled={busy !== null || !cleanup.localSimulations} onClick={() => setConfirmSimulationDelete(true)}><Trash2 className="h-4 w-4" aria-hidden="true" /> Delete all local simulation results</Button>
              )}
            </div>
          </div>
        ) : null}</div>
        <div className="grid gap-3 border border-border bg-s1 p-3">        <div className="grid min-w-0 gap-2 border-t border-border pt-4">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Reset: start over as a new system</span>
          {resetting ? (
            <div className="grid gap-2 border border-danger/50 bg-danger/5 p-2.5">
              <p className="text-xs text-md">
                Removes everything Pitwall keeps for this account: alphas, simulations and their results, hypotheses and trials, missions, campaigns, templates, notes, the catalog, settings and every <b>backup</b> and <b>export</b>. Running work is stopped first. Nothing is backed up, so it cannot be undone. You stay signed in; your alphas on BRAIN are not touched.
              </p>
              <Checkbox label="Also forget the AI providers and their keys" checked={forgetAi} onChange={(e) => setForgetAi(e.target.checked)} />
              <Input aria-label="Type RESET to confirm" placeholder="type RESET" value={resetWord} onChange={(e) => setResetWord(e.target.value)} className="font-data text-xs" />
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="fire" loading={busy === 'reset'} disabled={resetWord.trim() !== 'RESET' || (busy !== null && busy !== 'reset')} onClick={resetAll}>
                  <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" /> Reset everything
                </Button>
                <Button size="sm" variant="ghost" disabled={busy === 'reset'} onClick={() => setResetting(false)}>
                  Keep it
                </Button>
              </div>
            </div>
          ) : (
            <span>
              <Button size="sm" variant="ghost" disabled={!care} onClick={() => setResetting(true)}>
                <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" /> Reset everything…
              </Button>
            </span>
          )}
        </div>
        <div className="grid min-w-0 gap-2 border-t border-border pt-4">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Remove this account&apos;s data</span>
          {wiping && care ? (
            <div className="grid gap-2 border border-danger/40 bg-danger/5 p-2.5">
              <p className="text-xs text-md">
                Everything kept on this computer for <span className="font-data text-hi">{care.account}</span> is removed for good: research records, backups ({care.backups.length}), the remembered sign-in and password. Your alphas on BRAIN stay. Export what you want to keep first.
              </p>
              <Input aria-label="Type the account id to confirm" placeholder={`type ${care.account}`} value={wipeId} onChange={(e) => setWipeId(e.target.value)} className="font-data text-xs" />
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="fire" loading={busy === 'wipe'} disabled={wipeId.trim() !== care.account || (busy !== null && busy !== 'wipe')} onClick={wipe}>
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> Remove for good
                </Button>
                <Button size="sm" variant="ghost" disabled={busy === 'wipe'} onClick={() => setWiping(false)}>
                  Keep it
                </Button>
              </div>
            </div>
          ) : (
            <span>
              <Button size="sm" variant="ghost" disabled={!care} onClick={() => setWiping(true)}>
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> Remove from this computer…
              </Button>
            </span>
          )}
        </div>
</div>
      </div> : null}
      {section === 'storage' ? <div className="grid min-w-0 gap-3 border border-border bg-s1 p-3">
        <div className="grid min-w-0 gap-1 text-xs">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Data folder</span>
          <span className="break-all font-data text-md">{care?.folder ?? info?.home ?? '…'}</span>
          {care ? <span className="break-all font-data text-[11px] text-lo">backups in {care.backupsFolder}</span> : null}
        </div>
        {care?.synced ? (
          <Callout tone="gold" title={`This folder is inside ${care.synced}`}>
            A sync service can copy the database while Pitwall writes it and leave a damaged copy, or fight over two versions. Keep the data folder outside synced folders: use Move the data folder below. Copying a backup into a synced folder is safe.
          </Callout>
        ) : care ? (
          <p className="text-[11px] text-lo">The data folder is not in a folder a sync service copies.</p>
        ) : null}
        <div className="grid min-w-0 gap-2 border-t border-border pt-4">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Export</span>
          <div className="flex flex-wrap items-center gap-2">
            <NativeSelect className="min-h-9 w-auto py-1 text-sm" value={what} onChange={(e) => setWhat(e.target.value as ExportKind)} aria-label="What to export">
              {EXPORTS.map((x) => (
                <option key={x.value} value={x.value}>
                  {x.label}
                </option>
              ))}
            </NativeSelect>
            <NativeSelect className="min-h-9 w-auto py-1 text-sm" value={format} onChange={(e) => setFormat(e.target.value as ExportFormat)} aria-label="File format">
              {FORMATS.map((x) => (
                <option key={x.value} value={x.value}>
                  {x.label}
                </option>
              ))}
            </NativeSelect>
            <Button variant="outline" loading={busy === 'export'} disabled={!care || (busy !== null && busy !== 'export')} onClick={exportNow}>
              <Download className="h-4 w-4" aria-hidden="true" /> Export
            </Button>
          </div>
          {exported ? (
            <div className="flex min-w-0 items-center gap-2 text-[11px]">
              <span className="min-w-0 flex-1 truncate font-data text-md" title={exported.path}>
                {exported.rows.toLocaleString()} rows → {exported.path.split(/[\\/]/).pop()}
              </span>
              <Button size="sm" variant="ghost" onClick={() => reveal(exported.path)}>
                <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> Show
              </Button>
            </div>
          ) : (
            <span className="text-[11px] text-lo">A new file in the exports folder, for a spreadsheet or a notebook. `pitwall export` does the same from a terminal.</span>
          )}
        </div>
        <div className="grid min-w-0 gap-2 border-t border-border pt-4">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Move the data folder</span>
          {moved ? (
            <div className="grid gap-2 text-xs">
              <p className="text-md">
                Copied {moved.databases} database(s) and {moved.files} file(s) ({size(moved.bytes)}) to <span className="break-all font-data text-hi">{moved.to}</span>. Pitwall uses it from the next start; the old copy stays in <span className="break-all font-data">{moved.from}</span> until you remove it.
                {moved.pointer ? null : ' PITWALL_HOME is set: point it at the new folder.'}
              </p>
              {moved.synced ? <Callout tone="gold" title={`The new folder is inside ${moved.synced}`}>A sync service can copy the database half-written. Prefer a folder outside it.</Callout> : null}
              <span>
                <Button size="sm" variant="accent" onClick={() => api.appRestart().catch((e) => toast.error(errorMessage(e)))}>
                  <RotateCw className="h-3.5 w-3.5" aria-hidden="true" /> Restart now
                </Button>
              </span>
            </div>
          ) : moving ? (
            <div className="grid gap-2">
              <Input aria-label="New data folder" placeholder="/full/path/to/an/empty/folder" value={moveTo} onChange={(e) => setMoveTo(e.target.value)} className="font-data text-xs" />
              <p className="text-[11px] text-lo">
                Every database is copied as a consistent snapshot, the rest as files; the folder must be empty or new. Nothing may be with BRAIN or running while it copies. `pitwall data move` does the same.
              </p>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="accent" loading={busy === 'move'} disabled={!moveTo.trim() || (busy !== null && busy !== 'move')} onClick={move}>
                  <FolderInput className="h-3.5 w-3.5" aria-hidden="true" /> Copy and use it
                </Button>
                <Button size="sm" variant="ghost" disabled={busy === 'move'} onClick={() => setMoving(false)}>
                  Cancel
                </Button>
              </div>
            </div>
          ) : (
            <span>
              <Button size="sm" variant="outline" disabled={!care} onClick={() => setMoving(true)}>
                <FolderInput className="h-3.5 w-3.5" aria-hidden="true" /> Move to another folder…
              </Button>
            </span>
          )}
        </div>
      </div> : null}
      {section === 'backups' ? <div className="grid items-start gap-2 lg:grid-cols-[minmax(0,1fr)_minmax(0,2fr)]">
        <div className="grid gap-3 border border-border bg-s1 p-3">{policyRow}
        <div className="grid justify-items-start gap-2">
          <Button variant="accent" loading={busy === 'backup'} disabled={!care || (busy !== null && busy !== 'backup')} onClick={backUp}>
            <DatabaseBackup className="h-4 w-4" aria-hidden="true" /> Back up now
          </Button>
          <span className="text-[11px] text-lo">A consistent copy, taken while Pitwall keeps working. Pitwall also backs up once a day on its own.</span>
        </div>
        </div>
      <div className="grid min-w-0 content-start gap-2 border border-border bg-s1 p-3">
        <div className="flex items-center justify-between gap-2">
          <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Backups{care ? ` · ${care.backups.length}` : ''}</p>
          {care?.backups.length ? (
            <Button size="sm" variant="ghost" onClick={() => reveal(care.backups[0].path)}>
              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> Show folder
            </Button>
          ) : null}
        </div>
        {error ? <Callout tone="gold">{error}</Callout> : null}
        {!care && !error ? <Skeleton className="h-64" /> : null}
        {care && !care.backups.length ? <p className="text-sm text-md">No backups yet. With automatic backups on, the first is written a minute after you sign in.</p> : null}
        {care && care.backups.length ? (
          <ul className="grid gap-1.5">
            {care.backups.slice(page * 5, (page + 1) * 5).map((b) => {
              const k = KIND[b.kind];
              const asking = confirm === b.name;
              return (
                <li key={b.name} className={cn('grid min-w-0 gap-2 border p-2.5', asking ? 'border-gold/50 bg-gold/5' : 'border-border')}>
                  <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                    <span className="text-sm text-hi">{when(b.createdAt)}</span>
                    <Badge variant={k.variant}>{k.label}</Badge>
                    <span className="font-data text-[11px] text-lo">{size(b.bytes)}</span>
                    <span className="ml-auto flex gap-1">
                      {asking ? null : deleting === b.name ? (
                        <>
                          <Button size="sm" variant="danger" loading={busy === b.name} onClick={() => remove(b.name)}>
                            Delete it
                          </Button>
                          <Button size="sm" variant="ghost" onClick={() => setDeleting(null)}>
                            Keep
                          </Button>
                        </>
                      ) : (
                        <>
                          <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => setConfirm(b.name)}>
                            <ArchiveRestore className="h-3.5 w-3.5" aria-hidden="true" /> Restore
                          </Button>
                          <Button size="sm" variant="ghost" disabled={busy !== null} aria-label={`Delete ${b.name}`} title="Delete this backup" onClick={() => setDeleting(b.name)}>
                            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                          </Button>
                        </>
                      )}
                    </span>
                  </div>
                  <span className="truncate font-data text-[10px] text-lo" title={b.path}>
                    {b.name}
                  </span>
                  {asking ? (
                    <div className="grid gap-2">
                      <p className="text-xs text-md">
                        Your records go back to {when(b.createdAt)}: anything recorded since is replaced. The current state is backed up first, so you can undo this.
                        {care.inFlight || care.tasksRunning
                          ? ` ${care.inFlight} simulation job(s) in flight and ${care.tasksRunning} task(s) running now are cut short; finished simulations can be fetched again from BRAIN.`
                          : ''}
                      </p>
                      <div className="flex flex-wrap gap-2">
                        <Button size="sm" variant="fire" loading={busy === b.name} onClick={() => restore(b.name)}>
                          Restore this backup
                        </Button>
                        <Button size="sm" variant="ghost" disabled={busy === b.name} onClick={() => setConfirm(null)}>
                          Keep my records
                        </Button>
                      </div>
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
        ) : null}
        {care && care.backups.length > 5 ? <div className="flex items-center justify-end gap-2 text-xs text-lo">
          <Button size="sm" variant="ghost" disabled={!page} onClick={() => setBackupPage(page - 1)}>Previous</Button>
          <span>{page * 5 + 1}–{Math.min(care.backups.length, (page + 1) * 5)} of {care.backups.length}</span>
          <Button size="sm" variant="ghost" disabled={(page + 1) * 5 >= care.backups.length} onClick={() => setBackupPage(page + 1)}>Next</Button>
        </div> : null}
      </div></div> : null}
    </div>
  );
}
