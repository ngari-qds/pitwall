import { useEffect, useState } from 'react';
import { Button, Card, Input, KeyValue, ToggleRow } from '@pitwall/ui';
import { Check, Copy } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type TagMode, type TagState } from '../../ipc';

/**
 * The tag every alpha simulated through Pitwall gets on BRAIN: `pitwall_` and a short handle made
 * for this installation (or one you choose), plain `pitwall`, or tags of your own. The queue adds it after each simulation, a few at a
 * time, keeping the alpha's other tags. Find them on BRAIN, or pick them in a SuperAlpha selection.
 */
export function TagPanel() {
  const [state, setState] = useState<TagState | null>(null);
  const [handle, setHandle] = useState('');
  const [own, setOwn] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    api
      .tagState()
      .then((s) => {
        setState(s);
        setHandle(s.handle);
        setOwn(s.custom.join(', '));
      })
      .catch((e) => toast.error(errorMessage(e)));
  }, []);

  async function save(next: { handle?: string; enabled?: boolean; mode?: TagMode; custom?: string[] }) {
    setBusy(true);
    try {
      const s = await api.tagSet(next.handle ?? null, next.enabled ?? null, next.mode ?? null, next.custom ?? null);
      setState(s);
      setHandle(s.handle);
      setOwn(s.custom.join(', '));
      if (next.handle || next.mode || next.custom) toast.success(`New simulations are tagged ${s.tags.join(', ')}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  if (!state) return <p className="text-sm text-lo">Loading…</p>;
  const selection = `in(tags, "${state.tag}")`;
  return (
    <div className="grid items-start gap-2 xl:grid-cols-2">
      <Card flat className="grid gap-3 p-3">
      <div className="flex min-w-0 flex-wrap items-center gap-3 border border-border bg-s2/40 px-4 py-3">
        <span className="font-data text-2xl text-hi">{state.tags.join(', ')}</span>
        <Button size="sm" variant="ghost" onClick={() => navigator.clipboard?.writeText(state.tag).then(() => toast.success('Copied'))}>
          <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
        </Button>
      </div>
      <div className="grid gap-2" role="radiogroup" aria-label="How alphas are tagged">
        {(
          [
            ['handle', `pitwall_${state.handle}`, 'pitwall_ and this installation’s handle: yours apart from anyone else’s'],
            ['plain', 'pitwall', 'just pitwall'],
            ['custom', 'Your own tags', 'up to five, each 1 to 40 letters, digits, _ or -'],
          ] as [TagMode, string, string][]
        ).map(([mode, label, hint]) => (
          <label key={mode} className="flex cursor-pointer items-center gap-2 text-sm">
            <input type="radio" name="tag-mode" checked={state.mode === mode} disabled={busy || (mode === 'custom' && !state.custom.length && !own.trim())} onChange={() => void save(mode === 'custom' ? { mode, custom: own.split(',').map((t) => t.trim()).filter(Boolean) } : { mode })} />
            <span className="font-data text-hi">{label}</span>
            <span className="text-[11px] text-lo">{hint}</span>
          </label>
        ))}
      </div>
      <form
        className="flex min-w-0 flex-wrap items-end gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void save({ mode: 'custom', custom: own.split(',').map((t) => t.trim()).filter(Boolean) });
        }}
      >
        <label className="grid min-w-0 gap-1">
          <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Your own tags</span>
          <Input className="w-72 font-data" value={own} onChange={(e) => setOwn(e.target.value)} placeholder="research-q4, team_a" aria-label="Your own tags" />
        </label>
        <Button type="submit" variant="outline" loading={busy} disabled={!own.trim()}>
          <Check className="h-4 w-4" aria-hidden="true" /> Use these
        </Button>
      </form>
      <form
        className="flex min-w-0 flex-wrap items-end gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void save({ handle });
        }}
      >
        <label className="grid min-w-0 gap-1">
          <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Handle</span>
          <span className="flex items-center gap-1 font-data text-sm text-md">
            pitwall_
            <Input className="w-36 font-data" value={handle} maxLength={20} onChange={(e) => setHandle(e.target.value)} aria-label="Tag handle" />
          </span>
        </label>
        <Button type="submit" variant="outline" loading={busy} disabled={!handle.trim() || handle.trim().toLowerCase() === state.handle}>
          <Check className="h-4 w-4" aria-hidden="true" /> Use it
        </Button>
        <span className="pb-2 text-[11px] text-lo">2 to 12 lowercase letters, digits or _. Alphas tagged before keep their tag.</span>
      </form>
      </Card>
      <Card flat className="grid gap-3 p-3">
      <h3 className="text-sm font-semibold text-hi">Tagging activity</h3>
      <ToggleRow label="Tag the alphas Pitwall simulates" checked={state.enabled} disabled={busy} onChange={(e) => void save({ enabled: e.target.checked })} />
      <KeyValue
        items={[
          { label: 'Tagged on BRAIN', value: state.tagged.toLocaleString(), tone: 'success' },
          { label: 'Waiting for the queue', value: state.pending.toLocaleString(), tone: state.pending ? 'gold' : 'lo' },
          { label: 'Could not be tagged', value: state.failed.toLocaleString(), tone: state.failed ? 'danger' : 'lo' },
        ]}
      />
      <p className="text-xs leading-relaxed text-lo">
        The queue tags each new alpha after its simulation, three at a time between sends and polls, paced like every other request, and keeps the alpha’s other tags. On BRAIN, filter your alphas by the tag; in a SuperAlpha, <code className="font-data text-md">{selection}</code> picks only the ones Pitwall simulated.
      </p>
      </Card>
    </div>
  );
}
