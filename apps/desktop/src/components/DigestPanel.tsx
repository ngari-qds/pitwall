import { useEffect, useState } from 'react';
import { Button, Input, ToggleRow } from '@pitwall/ui';
import toast from 'react-hot-toast';
import { api, errorMessage, type Digest, type DigestSettings } from '../ipc';

/** The daily digest: once a day at your hour, what ran, what is ready to submit, the quota left. */
export function DigestPanel() {
  const [s, setS] = useState<DigestSettings | null>(null);
  const [last, setLast] = useState<Digest | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    api.digestSettings().then(setS).catch(() => setS({ enabled: true, hour: 18 }));
  }, []);
  async function save(next: DigestSettings) {
    try {
      setS(await api.digestSet(next));
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  async function now() {
    setBusy(true);
    try {
      setLast(await api.digestNow());
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="grid w-full min-w-0 gap-2">
      <ToggleRow label="Daily digest" checked={s?.enabled ?? true} disabled={!s} onChange={(e) => s && void save({ ...s, enabled: e.target.checked })} />
      <p className="text-xs text-md">Once a day: simulations in the last 24 hours, unsubmitted alphas that pass BRAIN&apos;s checks, campaigns running and the quota left.</p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="grid gap-1 text-[11px] text-lo">
          At (local hour, 0–23)
          <Input
            type="number"
            min={0}
            max={23}
            className="h-8 w-20 text-xs"
            value={s?.hour ?? 18}
            disabled={!s?.enabled}
            onChange={(e) => s && void save({ ...s, hour: Math.max(0, Math.min(23, Math.round(Number(e.target.value) || 0))) })}
          />
        </label>
        <Button size="sm" variant="outline" onClick={now} loading={busy}>
          Send one now
        </Button>
      </div>
      {last ? (
        <p className="border border-border p-2 text-xs text-md">
          <span className="font-semibold text-hi">{last.title}</span> · {last.body}
        </p>
      ) : null}
    </div>
  );
}
