import { useState } from 'react';
import { Button } from '@pitwall/ui';
import { api, type SimulationProcess } from '../ipc';

export function simulationJobStatus(process: SimulationProcess) {
  if (process.processStopped) return 'Stopped';
  if (process.processPaused && (process.waiting || process.running)) return 'Paused';
  if (process.running) return 'Running';
  if (process.waiting) return 'Waiting';
  if (process.failed) return 'Failed';
  return process.done ? 'Finished' : 'Cancelled';
}

export function SimulationJobActions({ process, busy, onAction, allowCancelWaiting = false }: {
  process: SimulationProcess;
  busy: boolean;
  onAction: (action: () => Promise<unknown>) => Promise<void>;
  allowCancelWaiting?: boolean;
}) {
  const [confirm, setConfirm] = useState<'stop' | 'cancel' | null>(null);
  const { campaignId, experimentId, processPaused, processStopped, waiting, running } = process;
  if (processStopped || !(waiting || running) || !(campaignId || experimentId)) return null;
  const pause = () => campaignId
    ? api.campaignAction(campaignId, processPaused ? 'resume' : 'pause')
    : api.queuePauseProcess(experimentId!, !processPaused);
  const stop = () => campaignId ? api.campaignAction(campaignId, 'stop') : api.queueStopProcess(experimentId!);

  async function act(action: () => Promise<unknown>) {
    setConfirm(null);
    await onAction(action);
  }

  return <>
    {campaignId || waiting > 0 ? <Button size="sm" variant="outline" disabled={busy} onClick={() => void act(pause)}>{processPaused ? 'Resume' : 'Pause'}</Button> : null}
    <Button size="sm" variant="ghost" disabled={busy} onClick={() => confirm === 'stop' ? void act(stop) : setConfirm('stop')}>{confirm === 'stop' ? 'Confirm stop' : 'Stop'}</Button>
    {allowCancelWaiting && !campaignId && waiting > 0 ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => confirm === 'cancel' ? void act(() => api.queueCancelProcessWaiting(experimentId!)) : setConfirm('cancel')}>{confirm === 'cancel' ? 'Confirm cancel' : 'Cancel waiting'}</Button> : null}
    {confirm ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => setConfirm(null)}>Keep running</Button> : null}
  </>;
}
