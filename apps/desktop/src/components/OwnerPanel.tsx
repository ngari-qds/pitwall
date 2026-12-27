import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Badge, Button, Callout, Field, Input } from '@pitwall/ui';
import { RefreshCw, ShieldOff, Upload } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type CheckinConfig, type CheckinRow, type IssuedEntry, type OwnerView } from '../ipc';
import { isEnabled } from '../lib/features';

function day(secs: number): string {
  return new Date(secs * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}

function ago(secs: number | null): string {
  if (!secs) return '—';
  const d = Math.max(0, Date.now() / 1000 - secs);
  if (d < 3600) return `${Math.max(1, Math.round(d / 60))} min ago`;
  if (d < 86_400) return `${Math.round(d / 3600)} h ago`;
  return `${Math.round(d / 86_400)} days ago`;
}

const heading = 'font-display text-sm font-bold uppercase tracking-wide text-hi';

/**
 * Owner tools: the licences you issued and revoking them (or a whole account), the signed
 * revocation list every copy reads, and the copies that reported in. Compiled out of public
 * releases (`PITWALL_LOCK=owner`) and shown only where the licence signing key is.
 */
export function OwnerPanel({ showCopies = false }: { showCopies?: boolean }) {
  const owner = isEnabled('owner');
  const [canIssue, setCanIssue] = useState(false);
  const [view, setView] = useState<OwnerView | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  useEffect(() => {
    if (!owner) return;
    api.licenseCanIssue().then(setCanIssue, () => setCanIssue(false));
  }, [owner]);
  useEffect(() => {
    if (canIssue) api.ownerView().then(setView, (e) => toast.error(errorMessage(e)));
  }, [canIssue]);
  if (!owner || !canIssue || !view) return null;

  async function run(key: string, p: Promise<OwnerView>, done: string) {
    setBusy(key);
    try {
      const v = await p;
      setView(v);
      if (v.publishError) toast.error('Saved, but the revocation list was not published: see below', { duration: 8000 });
      else toast.success(done);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  if (showCopies) return <CopiesInUse onRevokeAccount={(user) =>
    run(`acct:${user}`, api.ownerRevokeAccount(user, 'revoked from the copies list'), `Revoked every licence of ${user}`)} />;
  const r = view.register;
  return (
    <div className="grid w-full min-w-0 gap-3">
      <section>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className={heading}>Licences you issued</h3>
          <span className="flex items-center gap-2 text-[11px] text-lo">
            {r.unpublished ? <Badge variant="gold">changes not published</Badge> : r.publishedAt ? `revocations published ${ago(r.publishedAt)}` : 'no revocations published yet'}
            <Button size="sm" variant="outline" loading={busy === 'publish'} onClick={() => run('publish', api.ownerPublish(), `Revocation list published to ${view.repo}`)}>
              <Upload className="h-3.5 w-3.5" aria-hidden="true" /> Publish
            </Button>
          </span>
        </div>
        <p className="mt-0.5 text-[11px] leading-relaxed text-lo">
          Revoking signs a new revocation list and publishes it to {view.repo} (with the GitHub CLI, signed in as you). Every copy reads it within a few hours, or at once when it starts, and locks if its licence is listed.
        </p>
        {view.publishError ? (
          <Callout tone="gold" className="mt-3">
            {view.publishError}
          </Callout>
        ) : null}
        {r.licences.length === 0 ? (
          <p className="mt-3 text-sm text-md">None yet. Licences issued from now on are kept here; to revoke one issued earlier, revoke its account below.</p>
        ) : (
          <ul className="mt-3 grid gap-1.5">
            {[...r.licences].reverse().map((l) => (
              <LicenceRow
                key={l.id || l.license}
                entry={l}
                busy={busy === l.id}
                onRevoke={(reason) => run(l.id, api.ownerRevokeLicense(l.id, reason), `Revoked ${l.name}'s licence`)}
                onRestore={() => run(l.id, api.ownerRestoreLicense(l.id), `Restored ${l.name}'s licence`)}
              />
            ))}
          </ul>
        )}
      </section>

      <AccountRevocations view={view} busy={busy} run={run} />
    </div>
  );
}

function LicenceRow({ entry, busy, onRevoke, onRestore }: { entry: IssuedEntry; busy: boolean; onRevoke: (reason: string) => void; onRestore: () => void }) {
  const [asking, setAsking] = useState(false);
  const [reason, setReason] = useState('');
  const expired = entry.expires !== null && entry.expires * 1000 < Date.now();
  return (
    <li className="border border-border px-3 py-2">
      <div className="flex flex-wrap items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-sm text-hi">
          {entry.name} <span className="font-data text-xs text-lo">{entry.user}</span>
        </span>
        <span className="font-data text-[11px] text-lo" title={entry.id}>
          {entry.id.slice(0, 8)}
        </span>
        <span className="text-[11px] text-lo">{entry.expires ? `until ${day(entry.expires)}` : 'no end date'}</span>
        {entry.revoked ? <Badge variant="danger">revoked</Badge> : expired ? <Badge>expired</Badge> : <Badge variant="success">active</Badge>}
        {entry.revoked ? (
          <Button size="sm" variant="ghost" loading={busy} onClick={onRestore}>
            Restore
          </Button>
        ) : (
          <Button size="sm" variant="ghost" loading={busy} onClick={() => setAsking((a) => !a)}>
            <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" /> Revoke
          </Button>
        )}
      </div>
      {entry.revoked?.reason ? <p className="mt-1 text-[11px] text-lo">Revoked {day(entry.revoked.at)}: {entry.revoked.reason}</p> : null}
      {asking && !entry.revoked ? (
        <form
          className="mt-2 flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            setAsking(false);
            onRevoke(reason.trim());
          }}
        >
          <Field label="Reason (shown to them)">
            <Input className="h-8 w-72 text-xs" value={reason} onChange={(e) => setReason(e.target.value)} placeholder="e.g. licence shared" />
          </Field>
          <Button type="submit" size="sm" variant="accent">
            Revoke and publish
          </Button>
        </form>
      ) : null}
    </li>
  );
}

function AccountRevocations({ view, busy, run }: { view: OwnerView; busy: string | null; run: (key: string, p: Promise<OwnerView>, done: string) => Promise<void> }) {
  const [user, setUser] = useState('');
  const [reason, setReason] = useState('');
  function submit(e: FormEvent) {
    e.preventDefault();
    const u = user.trim();
    void run(`acct:${u}`, api.ownerRevokeAccount(u, reason.trim()), `Revoked every licence of ${u}`);
    setUser('');
    setReason('');
  }
  return (
    <section>
      <h3 className={heading}>Revoke an account</h3>
      <p className="mt-0.5 text-[11px] leading-relaxed text-lo">Every licence issued to a BRAIN account so far, including ones issued before this register existed. A licence you issue it later works again.</p>
      <form className="mt-3 flex flex-wrap items-end gap-2" onSubmit={submit}>
        <Field label="BRAIN user id">
          <Input className="h-9 w-36 font-data" value={user} onChange={(e) => setUser(e.target.value)} placeholder="AB12345" />
        </Field>
        <Field label="Reason (shown to them)">
          <Input className="h-9 w-64" value={reason} onChange={(e) => setReason(e.target.value)} />
        </Field>
        <Button type="submit" variant="outline" disabled={!user.trim()} loading={!!busy && busy === `acct:${user.trim()}`}>
          Revoke account
        </Button>
      </form>
      {view.register.accounts.length ? (
        <ul className="mt-3 grid gap-1">
          {view.register.accounts.map((a) => (
            <li key={a.user} className="flex flex-wrap items-center gap-2 text-xs">
              <span className="font-data text-hi">{a.user}</span>
              <span className="text-lo">
                revoked {day(a.at)}
                {a.reason ? `: ${a.reason}` : ''}
              </span>
              <Button size="sm" variant="ghost" loading={busy === `acct:${a.user}`} onClick={() => void run(`acct:${a.user}`, api.ownerRestoreAccount(a.user), `Restored ${a.user}`)}>
                Restore
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}

/** The copies that reported to your check-in service (a Cloudflare Worker you run). */
function CopiesInUse({ onRevokeAccount }: { onRevokeAccount: (user: string) => void }) {
  const [cfg, setCfg] = useState<CheckinConfig | null>(null);
  const [url, setUrl] = useState('');
  const [token, setToken] = useState('');
  const [rows, setRows] = useState<CheckinRow[] | null>(null);
  const [loading, setLoading] = useState(false);
  const load = useCallback(async () => {
    setLoading(true);
    try {
      setRows(await api.ownerUsers());
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    api.ownerCheckinConfig().then(
      (c) => {
        setCfg(c);
        setUrl(c.url ?? '');
        if (c.url && c.hasToken) void load();
      },
      () => setCfg(null),
    );
  }, [load]);
  async function save(e: FormEvent) {
    e.preventDefault();
    try {
      const c = await api.ownerSetCheckin(url.trim() || null, token.trim() ? token.trim() : null);
      setCfg(c);
      setToken('');
      toast.success('Check-in service saved');
      if (c.url && c.hasToken) void load();
    } catch (err) {
      toast.error(errorMessage(err));
    }
  }
  return (
    <section>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className={heading}>Copies in use</h3>
        {cfg?.url && cfg.hasToken ? (
          <Button size="sm" variant="ghost" loading={loading} onClick={() => void load()}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Refresh
          </Button>
        ) : null}
      </div>
      <p className="mt-0.5 text-[11px] leading-relaxed text-lo">Public builds made with PITWALL_CHECKIN_URL report here a few times a day. The owner token is kept in your OS keychain.</p>
      <form className="mt-3 flex flex-wrap items-end gap-2" onSubmit={save}>
        <Field label="Check-in service URL">
          <Input className="h-9 w-80" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://pitwall-checkin.you.workers.dev" />
        </Field>
        <Field label={cfg?.hasToken ? 'Owner token (saved; type to replace)' : 'Owner token'}>
          <Input className="h-9 w-56" type="password" value={token} onChange={(e) => setToken(e.target.value)} autoComplete="off" />
        </Field>
        <Button type="submit" variant="outline">
          Save
        </Button>
      </form>
      {rows ? (
        rows.length === 0 ? (
          <p className="mt-3 text-sm text-md">No copy has reported in yet.</p>
        ) : (
          <div className="mt-3 overflow-x-auto">
            <table className="w-full min-w-[40rem] text-left text-xs">
              <thead className="text-[10px] uppercase tracking-widest text-lo">
                <tr>
                  <th className="py-1 pr-2 font-semibold">Who</th>
                  <th className="py-1 pr-2 font-semibold">Version</th>
                  <th className="py-1 pr-2 font-semibold">System</th>
                  <th className="py-1 pr-2 font-semibold">Last seen</th>
                  <th className="py-1 pr-2 font-semibold">Licence</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {rows.map((c) => (
                  <tr key={`${c.user}:${c.install ?? ''}`} className="border-t border-border">
                    <td className="py-1.5 pr-2">
                      <span className="text-hi">{c.name ?? '—'}</span> <span className="font-data text-lo">{c.user}</span>
                    </td>
                    <td className="py-1.5 pr-2 font-data">{c.version ?? '—'}</td>
                    <td className="py-1.5 pr-2">{[c.os, c.arch].filter(Boolean).join(' · ') || '—'}</td>
                    <td className="py-1.5 pr-2">{ago(c.lastSeen)}</td>
                    <td className="py-1.5 pr-2 font-data text-lo" title={c.licenseId ?? 'issued before licence ids'}>
                      {c.licenseId ? c.licenseId.slice(0, 8) : 'old'}
                    </td>
                    <td className="py-1.5 text-right">
                      <Button size="sm" variant="ghost" onClick={() => onRevokeAccount(c.user)}>
                        <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" /> Revoke
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )
      ) : null}
    </section>
  );
}
