import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Field, Input, NativeSelect } from '@pitwall/ui';
import { errorMessage } from '../ipc';
import { openWebResearchSource } from '../lib/intent';

interface BrowserTab {
  id: string;
  title: string;
  kind: 'brain' | 'research';
  publicUrl: string | null;
}

export function PilotSignedBrowser({ onUseSource }: { onUseSource: () => void }) {
  const [target, setTarget] = useState('simulate');
  const [researchUrl, setResearchUrl] = useState('');
  const [expanded, setExpanded] = useState(false);
  const [tabs, setTabs] = useState<BrowserTab[]>([]);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  useEffect(() => {
    if (!expanded || pending) return;
    let live = true;
    async function refresh() {
      try {
        const state = await invoke<{ tabs: BrowserTab[] }>('pilot_signed_browser', { action: 'status' });
        if (live) setTabs(state.tabs);
      } catch (error) {
        if (live) setError(errorMessage(error));
      }
    }
    void refresh();
    const timer = window.setInterval(() => void refresh(), 5000);
    return () => { live = false; window.clearInterval(timer); };
  }, [expanded, pending]);

  async function control(action: string, tabId?: string) {
    setPending(true);
    setError('');
    setNotice('');
    try {
      const state = await invoke<{ tabs: BrowserTab[] }>('pilot_signed_browser', {
        action, tabId, target: action === 'research' ? researchUrl.trim() : target,
      });
      setTabs(state.tabs);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setPending(false);
    }
  }

  return <details className="rounded border border-border p-2.5" onToggle={(event) => setExpanded(event.currentTarget.open)}>
    <summary className="cursor-pointer text-sm font-semibold">Pilot browser</summary>
    <div className="mt-2 grid min-w-0 gap-3">
      <p className="text-xs text-md">Use your regular browser for its existing BRAIN session, or sign in once in a Pitwall browser tab. Pitwall's BRAIN tabs share the same saved session.</p>
      <Field label="BRAIN page"><NativeSelect value={target} onChange={(e) => setTarget(e.target.value)}>
        <option value="simulate">Simulate</option><option value="alphas">Alphas</option><option value="data">Data</option>
        <option value="competitions">Competitions</option><option value="spc">SPC submissions</option>
        <option value="community">Community</option><option value="support">Support</option>
      </NativeSelect></Field>
      <div className="flex flex-wrap gap-1.5">
        <Button size="sm" type="button" variant="accent" disabled={pending} onClick={() => void control('open')}>New BRAIN tab</Button>
        <Button size="sm" type="button" variant="outline" disabled={pending} onClick={() => void control('external')}>Open in my browser</Button>
      </div>
      <div className="flex flex-wrap items-end gap-2">
        <Field label="Public research URL" className="min-w-0 flex-1">
          <Input value={researchUrl} onChange={(e) => setResearchUrl(e.target.value)} placeholder="https://…" />
        </Field>
        <Button size="sm" type="button" variant="outline" disabled={pending || !researchUrl.trim()} onClick={() => void control('research')}>New research tab</Button>
      </div>
      {tabs.map((tab) => <div key={tab.id} className="grid min-w-0 gap-2 rounded border border-border p-2">
        <div className="flex min-w-0 items-center gap-2">
          <Badge>{tab.kind === 'brain' ? 'BRAIN' : 'Research'}</Badge>
          <span className="truncate text-xs" title={tab.title}>{tab.title}</span>
        </div>
        <div className="flex flex-wrap gap-1">
          <Button size="sm" variant="outline" disabled={pending} onClick={() => void control('focus', tab.id)}>Switch to tab</Button>
          <Button size="sm" variant="ghost" disabled={pending} onClick={() => void control('reload', tab.id)}>Reload</Button>
          {tab.publicUrl ? <Button size="sm" variant="ghost" onClick={() => void navigator.clipboard.writeText(tab.publicUrl!).then(
            () => setNotice('Source link copied. Paste it into Community drafts or Web research.'), () => setError('Could not copy the source link'))}>Copy source link</Button> : null}
          {tab.publicUrl ? <Button size="sm" variant="ghost" onClick={() => { onUseSource(); openWebResearchSource(tab.publicUrl!); }}>Use as source</Button> : null}
          <Button size="sm" variant="ghost" disabled={pending} onClick={() => void control('close', tab.id)}>Close tab</Button>
        </div>
      </div>)}
      {notice ? <p role="status" className="text-xs text-md">{notice}</p> : null}
      {error ? <Callout tone="danger">{error}</Callout> : null}
    </div>
  </details>;
}
