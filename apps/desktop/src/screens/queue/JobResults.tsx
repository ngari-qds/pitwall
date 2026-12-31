import { useEffect, useState } from 'react';
import { Badge, Button, Card } from '@pitwall/ui';
import { api, errorMessage, type ManualTrial, type SimulationProcess, type Task, type TaskLogEntry } from '../../ipc';

export function titleCaseJob(title: string) {
  return title.trim().replace(/^\p{L}/u, (letter) => letter.toLocaleUpperCase());
}

const PAGE = 40;
const metric = (value: number | null) => value != null && Number.isFinite(value) ? value.toFixed(2) : '—';
const progressLabel = (value: string) => titleCaseJob(value.replaceAll('_', ' '));

export function QueueJobResults({ target, process, task, onAlpha, onRepair }: {
  target: { id: string; task: boolean };
  process?: SimulationProcess;
  task?: Task;
  onAlpha: (id: string) => void;
  onRepair: (id: string) => void;
}) {
  const [page, setPage] = useState(0);
  const [rows, setRows] = useState<ManualTrial[] | null>(null);
  const [log, setLog] = useState<{ task: Task; log: TaskLogEntry[] } | null>(null);
  const [error, setError] = useState('');
  // The Queue's existing poll drives refreshes without a second independent timer.
  const revision = task?.updatedAt ?? [process?.done, process?.failed, process?.waiting, process?.running, process?.cancelled].join('|');
  useEffect(() => {
    let current = true;
    setError('');
    const fail = (e: unknown) => { if (current) setError(errorMessage(e)); };
    if (target.task) void api.taskView(target.id).then((next) => { if (current) setLog(next); }).catch(fail);
    else void api.queueProcessResults(target.id, page * PAGE, PAGE + 1).then((next) => { if (current) setRows(next); }).catch(fail);
    return () => { current = false; };
  }, [target.id, target.task, revision, page]);

  if (error) return <p role="alert" className="text-xs text-danger-ink">{error}</p>;
  if (target.task) {
    if (!log) return <p role="status" className="text-xs text-lo">Loading job results…</p>;
    const { state, progress, checkpoint, lastError } = log.task;
    const result = checkpoint && typeof checkpoint === 'object' && 'result' in checkpoint ? checkpoint.result : null;
    return <div className="grid gap-2">
      <Card flat className="grid gap-1 p-3"><Badge variant="neutral" className="justify-self-start">{progressLabel(state)}</Badge>
        <p className="text-sm">{progress.message || 'No progress recorded yet.'}</p>
        {progress.total != null ? <p className="text-xs text-lo">{progress.done} of {progress.total} complete</p> : null}
        {lastError ? <p className="text-xs text-danger-ink">{lastError}</p> : null}
      </Card>
      {result != null ? <Card flat className="p-3"><h3 className="mb-1 text-sm font-semibold">Result details</h3>
        <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words text-xs">{JSON.stringify(result, null, 2)}</pre>
      </Card> : null}
      {log.log.length ? <Card flat className="p-3"><h3 className="mb-1 text-sm font-semibold">Job history</h3>
        <ul className="max-h-60 divide-y divide-border overflow-auto text-xs">{log.log.map((event) => <li key={event.id} className="grid gap-1 py-1.5 sm:grid-cols-[10rem_1fr]"><time className="font-data text-lo">{new Date(event.at).toLocaleString()}</time>{event.message}</li>)}</ul>
      </Card> : null}
    </div>;
  }
  return <div className="grid gap-2">
    {process ? <Card flat className="flex flex-wrap gap-2 p-2 text-xs">
      <Badge variant="success">{process.done} complete</Badge>
      <Badge variant="neutral">{process.waiting} {process.processStopped ? 'pending after stop' : process.processPaused ? 'held while paused' : 'pending'}</Badge>
      <Badge variant="accent">{process.running} with BRAIN</Badge>
      {process.failed || process.cancelled ? <Badge variant="gold">{process.failed} failed · {process.cancelled} stopped or cancelled</Badge> : null}
    </Card> : null}
    {!rows ? <p role="status" className="text-xs text-lo">Loading job results…</p> : !rows.length ? <p className="text-xs text-lo">No results on this page.</p> : (
      <Card flat padded={false} className="min-w-0 overflow-hidden">
        <table className="w-full table-fixed text-left text-xs">
          <colgroup><col /><col className="w-[23%]" /><col className="w-[13%]" /><col className="w-[13%]" /><col className="w-[16%]" /></colgroup>
          <thead className="sticky top-0 bg-s2"><tr>{['Result', 'Status', 'Sharpe', 'Fitness', 'Turnover'].map((label) => <th className="px-1 py-1.5 [overflow-wrap:anywhere] sm:px-2" key={label}>{label}</th>)}</tr></thead>
          <tbody>{rows.slice(0, PAGE).map((row) => <tr className="border-t border-border" key={row.id}>
            <td className="min-w-0 px-1 py-1.5 sm:px-2">
              {row.alphaId ? <button type="button" className="ah-focus-ring block max-w-full truncate text-accent-ink" onClick={() => onAlpha(row.alphaId!)}>{row.alphaId}</button> : null}
              {row.alphaId ? <button type="button" className="ah-focus-ring text-[10px] text-md underline" onClick={() => onRepair(row.alphaId!)}>Repair</button> : null}
              <div className="truncate font-data text-lo" title={row.expression}>{row.expression}</div>
              {row.error?.message ? <p className="truncate text-danger-ink" title={row.error.message}>{row.error.message}</p> : null}
            </td>
            <td className="px-1 py-1.5 [overflow-wrap:anywhere] sm:px-2">{process?.processPaused && ['planned', 'queued'].includes(row.state) ? (process.processStopped ? 'Pending · stopped' : 'Pending · paused') : progressLabel(row.state)}</td>
            <td className="px-1 py-1.5 font-data sm:px-2" title={row.sharpe == null ? undefined : `As simulated: ${metric(row.sharpe)}`}>{metric(row.sharpe == null ? null : Math.abs(row.sharpe))}</td>
            <td className="px-1 py-1.5 font-data sm:px-2" title={row.fitness == null ? undefined : `As simulated: ${metric(row.fitness)}`}>{metric(row.fitness == null ? null : Math.abs(row.fitness))}</td>
            <td className="px-1 py-1.5 font-data sm:px-2">{row.turnover == null ? '—' : `${metric(row.turnover * 100)}%`}</td>
          </tr>)}</tbody>
        </table>
      </Card>
    )}
    <div className="flex items-center gap-2 text-xs text-lo">
      <Button size="sm" variant="outline" disabled={page === 0} onClick={() => setPage((n) => n - 1)}>Previous</Button>
      <span>Page {page + 1}</span>
      <Button size="sm" variant="outline" disabled={!rows || rows.length <= PAGE} onClick={() => setPage((n) => n + 1)}>Next</Button>
    </div>
  </div>;
}
