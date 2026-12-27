import { useEffect, useState, type FormEvent } from 'react';
import { Button, Checkbox, Field, Input, KeyValue, Textarea } from '@pitwall/ui';
import toast from 'react-hot-toast';
import { api, errorMessage, type IssuedLicense, type LicenseStatus } from '../ipc';
import { isEnabled } from '../lib/features';

function day(secs: number): string {
  return new Date(secs * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}

/** The licence in Settings → Session: who it is for, until when, and a place to paste a renewal. */
export function LicensePanel() {
  const [status, setStatus] = useState<LicenseStatus | null>(null);
  const [open, setOpen] = useState(false);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.licenseStatus().then(setStatus, () => setStatus(null));
  }, []);
  if (!status || status.state === 'notRequired' || status.state === 'signedOut') return null;

  async function replace(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      setStatus(await api.licenseInstall(text));
      setText('');
      setOpen(false);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  const days = status.expires ? Math.floor((status.expires * 1000 - Date.now()) / 86_400_000) : null;
  return (
    <div className="min-w-0">
      <KeyValue
        items={[
          { label: 'Licence', value: status.name ? `for ${status.name}` : status.state },
          {
            label: 'Valid until',
            value: status.expires ? `${day(status.expires)}${days !== null ? ` (${Math.max(days, 0)} days)` : ''}` : 'no end date',
            tone: days !== null && days <= 14 ? 'gold' : 'success',
          },
        ]}
      />
      {status.reports ? (
        <p className="mt-3 text-xs text-lo">This copy tells its owner a few times a day that it is in use: your BRAIN user id, the app version and your system. Nothing about your research is sent.</p>
      ) : null}
      {open ? (
        <form className="mt-4 grid gap-3" onSubmit={replace}>
          <Field label="New licence" error={error ?? undefined}>
            <Textarea rows={3} className="font-data text-xs" placeholder="PITWALL1.…" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
          <div className="flex gap-2">
            <Button type="submit" variant="accent" loading={busy} disabled={!text.trim()}>
              Use this licence
            </Button>
            <Button type="button" variant="ghost" onClick={() => setOpen(false)}>
              Cancel
            </Button>
          </div>
        </form>
      ) : (
        <Button className="mt-4" variant="outline" size="sm" onClick={() => setOpen(true)}>
          Paste a renewed licence
        </Button>
      )}
    </div>
  );
}

/**
 * Issue a licence from the app, shown only on the machine that holds the signing key (the owner's).
 * Give a person's BRAIN user id; send them the signed text, which they paste into Pitwall after
 * signing in. Replaces the `pitwall license issue` command line.
 */
export function LicenseIssuePanel() {
  const [canIssue, setCanIssue] = useState(false);
  const [user, setUser] = useState('');
  const [name, setName] = useState('');
  const [days, setDays] = useState('365');
  const [never, setNever] = useState(false);
  const [issued, setIssued] = useState<IssuedLicense | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Owner tools are compiled out of public releases (PITWALL_LOCK=owner); never ask there.
  const owner = isEnabled('owner');
  useEffect(() => {
    if (owner) api.licenseCanIssue().then(setCanIssue, () => setCanIssue(false));
  }, [owner]);
  if (!owner) return null;
  if (!canIssue) return <p className="text-xs text-lo">A local signing key is required to issue a licence.</p>;

  async function issue(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      setIssued(await api.licenseIssue(user.trim(), name.trim(), never ? null : Math.max(1, Math.round(Number(days) || 365))));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="min-w-0">
      <h3 className="font-display text-sm font-bold uppercase tracking-wide text-hi">Issue a licence</h3>
      <p className="mt-0.5 text-[11px] leading-relaxed text-lo">
        Only on this machine, which holds your signing key. Enter someone&apos;s BRAIN user id (the one Pitwall shows them before they have a licence) and send them the text — they paste it in after signing in.
      </p>
      <form className="mt-3 grid gap-3" onSubmit={issue}>
        <div className="grid grid-cols-2 gap-3">
          <Field label="BRAIN user id">
            <Input className="font-data" value={user} onChange={(e) => setUser(e.target.value)} placeholder="AB12345" aria-label="BRAIN user id" />
          </Field>
          <Field label="Name (for your records)">
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="Jane Doe" aria-label="Name" />
          </Field>
        </div>
        <div className="flex flex-wrap items-end gap-4">
          <Field label="Days valid">
            <Input className="w-28" type="number" min={1} value={days} disabled={never} onChange={(e) => setDays(e.target.value.replace(/[^0-9]/g, ''))} aria-label="Days valid" />
          </Field>
          <Checkbox label="Never expires" checked={never} onChange={(e) => setNever(e.target.checked)} />
        </div>
        {error ? <p className="text-xs text-danger-ink">{error}</p> : null}
        <div>
          <Button type="submit" variant="accent" loading={busy} disabled={!user.trim() || !name.trim()}>
            Issue licence
          </Button>
        </div>
      </form>
      {issued ? (
        <div className="mt-4 grid gap-2">
          <p className="text-xs text-md">
            Licence for <span className="text-hi">{issued.name}</span> ({issued.user}){issued.expires ? `, valid until ${day(issued.expires)}` : ', never expires'}. Send them this:
          </p>
          <Textarea readOnly rows={3} className="font-data text-xs" value={issued.license} onFocus={(e) => e.currentTarget.select()} aria-label="Issued licence text" />
          <div>
            <Button size="sm" variant="outline" onClick={() => { navigator.clipboard?.writeText(issued.license).then(() => toast.success('Licence copied')).catch(() => {}); }}>
              Copy licence
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
