import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Field, NativeSelect } from '@pitwall/ui';
import { errorMessage } from '../ipc';

export function PilotSignedBrowser() {
  const [target, setTarget] = useState('simulate');
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  async function control(action: string) {
    setPending(true); setError('');
    try { setOpen((await invoke<{open: boolean}>('pilot_signed_browser', { action, target })).open); }
    catch (reason) { setError(errorMessage(reason)); }
    finally { setPending(false); }
  }
  return <details className="rounded border border-border p-2.5">
    <summary className="cursor-pointer text-sm font-semibold">Signed-in BRAIN browser</summary>
    <div className="mt-2 grid gap-2">
      <p className="text-xs text-md">BRAIN opens in a separate browser window. Sign in there when asked. Its login stays in that browser profile.</p>
      <Field label="BRAIN page"><NativeSelect value={target} onChange={(e) => setTarget(e.target.value)}>
        <option value="simulate">Simulate</option><option value="alphas">Alphas</option><option value="data">Data</option>
        <option value="competitions">Competitions</option><option value="spc">SPC submissions</option><option value="support">Support</option>
      </NativeSelect></Field>
      <div className="flex flex-wrap gap-1.5">
        <Button size="sm" type="button" variant="accent" disabled={pending} onClick={() => void control('open')}>Open page</Button>
        <Button size="sm" type="button" variant="outline" disabled={pending || !open} onClick={() => void control('focus')}>Focus browser</Button>
        <Button size="sm" type="button" variant="outline" disabled={pending || !open} onClick={() => void control('reload')}>Reload</Button>
        <Button size="sm" type="button" variant="ghost" disabled={pending || !open} onClick={() => void control('close')}>Close browser</Button>
        {open ? <Badge>Open</Badge> : null}
      </div>
      {error ? <Callout tone="danger">{error}</Callout> : null}
    </div>
  </details>;
}
