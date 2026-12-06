import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, SkeletonText, Textarea } from '@pitwall/ui';
import { BadgeCheck, Copy, ExternalLink, Fingerprint, KeyRound, Lock, RefreshCw, Trash2 } from 'lucide-react';
import { api, errorMessage, type LicenseStatus, type LockReason, type SessionState } from '../ipc';
import { copyText } from '../components/AlphaActions';
import { Logo } from '../components/Logo';
import { GateCurves } from '../components/GateArt';
import { Backdrop } from '../components/Backdrop';

const PRINCIPLES = [
  ['Every trial counts', 'Each simulation is recorded, so your Sharpe ratios are judged against everything you tried.'],
  ['Hypothesis first', 'Write down the idea and how it could fail before the first simulation.'],
  ['Quota is capital', 'Duplicates are caught before they cost a simulation; every action states its cost.'],
] as const;

/**
 * Whether a session was active in this run of the app. A biometric link only exists after you
 * clicked (Sign in or Verify); at a fresh launch the one from your Sign in opens straight away.
 */
let sessionSeen = false;
/** The check you just asked for: its link is already open in the browser. */
let requested = false;
export function noteSessionActive() {
  sessionSeen = true;
  requested = false;
}

function lockMessage(reason: LockReason): string {
  switch (reason.kind) {
    case 'biometricRequired':
      return 'Your BRAIN session ended and BRAIN asks for a biometric check to continue. Every task is paused and resumes once you are back.';
    case 'expired':
      return 'Your BRAIN session expired. Enter your password to continue where you left off.';
    case 'passwordRejected':
      return 'BRAIN rejected the remembered password. It may have changed on the website; it has been forgotten here.';
    case 'captchaRequired':
      return 'BRAIN wants a captcha after several failed sign-ins. Sign in once on the BRAIN website, then try again here.';
    case 'unreachable':
      return `BRAIN could not be reached to renew the session (${reason.detail}). Check your connection; Pitwall retries on the next action.`;
  }
}

/** Everything shown while there is no active session: sign in, locked, biometric. */
export function Gate({ session }: { session: SessionState }) {
  return (
    <GateFrame>
      {session.state === 'restoring' ? <Restoring /> : null}
      {session.state === 'biometricRequired' ? <Biometric email={session.email} /> : null}
      {session.state === 'locked' && session.reason.kind === 'biometricRequired' ? <Ended email={session.email} /> : null}
      {session.state === 'signedOut' || session.state === 'authenticating' || (session.state === 'locked' && session.reason.kind !== 'biometricRequired') ? <SignIn session={session} /> : null}
    </GateFrame>
  );
}

/** Signed in to BRAIN, but this account has no good licence for this copy of Pitwall. */
export function LicenseGate({ status, onChange }: { status: LicenseStatus; onChange: (s: LicenseStatus) => void }) {
  return (
    <GateFrame>
      <LicenseCard status={status} onChange={onChange} />
    </GateFrame>
  );
}

function GateFrame({ children }: { children: React.ReactNode }) {
  return (
    <div className="grid h-full grid-cols-1 lg:grid-cols-[minmax(420px,5fr)_7fr]">
      <aside className="relative hidden flex-col justify-between overflow-hidden bg-ink p-12 text-white lg:flex">
        <GateCurves />
        <div className="relative flex items-center gap-3">
          <Logo className="h-8 w-8" />
          <span className="font-display text-2xl font-extrabold uppercase tracking-wider">Pitwall</span>
        </div>
        <div className="relative">
          <span className="mb-6 block h-px w-10 bg-accent" aria-hidden="true" />
          <h1 className="font-display text-5xl font-extrabold uppercase leading-none">Research,<br />not roulette.</h1>
          <ul className="mt-10 grid max-w-md gap-6">
            {PRINCIPLES.map(([title, body]) => (
              <li key={title}>
                <p className="font-body text-xs font-semibold uppercase tracking-widest text-accent">{title}</p>
                <p className="mt-1 text-sm leading-relaxed text-white/70">{body}</p>
              </li>
            ))}
          </ul>
        </div>
        <p className="relative font-body text-[10px] uppercase tracking-widest text-white/40">Local-first · your data stays on this machine</p>
      </aside>
      <main className="relative flex items-center justify-center overflow-y-auto bg-s2 p-6">
        <Backdrop />
        <div className="pw-gate-card relative w-full max-w-md">{children}</div>
      </main>
    </div>
  );
}

function day(secs: number): string {
  return new Date(secs * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}

const TITLES: Partial<Record<LicenseStatus['state'], string>> = {
  expired: 'Licence expired',
  revoked: 'Licence revoked',
  unchecked: 'Licence not checked',
  unverified: 'Account not confirmed',
};

function licenseMessage(s: LicenseStatus): string {
  switch (s.state) {
    case 'expired':
      return `Your licence expired${s.expires ? ` on ${day(s.expires)}` : ''}. Ask the owner of this copy for a new one and paste it below.`;
    case 'wrongAccount':
      return `The licence on this computer is for BRAIN account ${s.licensedUser ?? 'another account'}, not the one signed in. Paste the licence issued for yours.`;
    case 'invalid':
      return `The licence on this computer does not check out${s.message ? ` (${s.message})` : ''}. Paste a fresh copy of it.`;
    case 'revoked':
      return `The owner of this copy revoked your licence${s.message?.includes(': ') ? ` (${s.message.split(': ').slice(1).join(': ')})` : ''}, so Pitwall is locked. Your records stay on this computer. If this is a mistake, ask the owner for a new licence and paste it below.`;
    case 'unchecked':
      return "Pitwall could not reach its owner's licence list for over a week, so it is locked until it can. Connect to the internet and press Check again.";
    case 'unverified':
      return `BRAIN could not confirm which account is signed in${s.message ? ` (${s.message.replace(/^BRAIN could not confirm the signed-in account: /, '')})` : ''}. Check your connection and press Check again, or sign out and in.`;
    default:
      return 'This copy of Pitwall is for people its owner allows. Send them your BRAIN user id below; they send back a licence to paste here.';
  }
}

function LicenseCard({ status, onChange }: { status: LicenseStatus; onChange: (s: LicenseStatus) => void }) {
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [checking, setChecking] = useState(false);
  const [removal, setRemoval] = useState<string | null>(null);
  async function recheck() {
    setChecking(true);
    try {
      onChange(await api.licenseRefresh());
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setChecking(false);
    }
  }
  async function uninstall() {
    try {
      setRemoval((await api.appUninstall()).message);
    } catch (err) {
      setRemoval(errorMessage(err));
    }
  }
  async function activate(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onChange(await api.licenseInstall(text));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }
  async function signOut() {
    setLeaving(true);
    try {
      await api.signOut(false);
    } finally {
      setLeaving(false);
    }
  }
  return (
    <Card className="p-8">
      <span className="mb-5 block h-px w-10 bg-accent" aria-hidden="true" />
      <div className="flex items-center justify-between gap-3">
        <h2 className="font-display text-4xl font-bold uppercase leading-none text-hi">{TITLES[status.state] ?? 'Licence needed'}</h2>
        <BadgeCheck className="h-6 w-6 text-accent-ink" aria-hidden="true" />
      </div>
      <p className="mt-3 text-sm leading-relaxed text-md">{licenseMessage(status)}</p>
      {status.state === 'unchecked' || status.state === 'unverified' || status.state === 'revoked' ? (
        <div className="mt-4 flex flex-wrap gap-2">
          <Button variant="outline" size="sm" loading={checking} onClick={recheck}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Check again
          </Button>
          {status.state === 'revoked' ? (
            <Button variant="ghost" size="sm" onClick={uninstall}>
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> Uninstall Pitwall
            </Button>
          ) : null}
        </div>
      ) : null}
      {removal ? <p className="mt-2 text-xs text-md">{removal}</p> : null}
      <div className="mt-6 grid gap-1.5">
        <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Your BRAIN user id</span>
        <div className="flex items-center justify-between gap-2 border border-border bg-s2 px-3 py-2">
          <span className="select-all font-data text-sm text-hi">{status.userId ?? '—'}</span>
          {status.userId ? (
            <Button variant="ghost" size="sm" onClick={() => copyText(status.userId ?? '', 'User id')} aria-label="Copy your BRAIN user id">
              <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
            </Button>
          ) : null}
        </div>
      </div>
      <form className="mt-5 grid gap-4" onSubmit={activate}>
        <Field label="Licence" error={error ?? undefined}>
          <Textarea rows={4} className="font-data text-xs" placeholder="PITWALL1.…" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
        </Field>
        <Button type="submit" variant="accent" size="lg" full loading={busy} disabled={!text.trim()}>
          Activate
        </Button>
      </form>
      <p className="mt-4 text-xs text-lo">
        Wrong account?{' '}
        <button type="button" className="font-semibold text-accent-ink underline-offset-2 hover:underline disabled:opacity-60" onClick={signOut} disabled={leaving}>
          Sign out
        </button>
      </p>
    </Card>
  );
}

function Restoring() {
  return (
    <Card className="grid gap-4 p-8">
      <p className="font-body text-xs font-semibold uppercase tracking-widest text-lo">Restoring your session</p>
      <SkeletonText className="w-2/3" />
      <SkeletonText className="w-1/2" />
    </Card>
  );
}

function SignIn({ session }: { session: Extract<SessionState, { state: 'signedOut' | 'authenticating' | 'locked' }> }) {
  const locked = session.state === 'locked' ? session : null;
  // The remembered account arrives masked (`ed•••l@g•••.com`): it is shown, never typed into, and
  // sent back as it is; the core signs in with the address it remembers.
  const known = session.state === 'signedOut' ? session.email : session.email;
  const [email, setEmail] = useState('');
  // One BRAIN account per device: once one has signed in here, it is the only one offered.
  const useKnown = !!known;
  const [password, setPassword] = useState('');
  const [remember, setRemember] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const busy = session.state === 'authenticating';
  const passwordRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (known) passwordRef.current?.focus();
  }, [known]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    try {
      await api.signIn(useKnown && known ? known : email.trim(), password, remember);
      setPassword('');
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <Card className="p-8">
      <div className="mb-8">
        <span className="mb-5 block h-px w-10 bg-accent" aria-hidden="true" />
        <div className="flex items-center justify-between gap-3">
          <h2 className="font-display text-4xl font-bold uppercase leading-none text-hi">{locked ? 'Session locked' : 'Sign in'}</h2>
          {locked ? <Lock className="h-6 w-6 text-gold-ink" aria-hidden="true" /> : <KeyRound className="h-6 w-6 text-accent-ink" aria-hidden="true" />}
        </div>
        <p className="mt-3 text-sm leading-relaxed text-md">
          {locked ? lockMessage(locked.reason) : 'Use your WorldQuant BRAIN account. Pitwall talks to BRAIN only through its API, at your request.'}
        </p>
      </div>
      <form className="grid gap-5" onSubmit={submit}>
        {useKnown ? (
          <div className="grid gap-1.5">
            <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Account</span>
            <div className="flex items-center justify-between gap-2 border border-border bg-s2 px-3 py-2">
              <span className="font-data text-sm text-hi" title="Shown masked for your privacy">{known}</span>
              <span className="text-[11px] text-lo" title="Pitwall keeps one BRAIN account per device; Settings → Data & backups → Remove the account wipes it from this device">this device&apos;s account</span>
            </div>
          </div>
        ) : (
          <Field label="Email">
            <Input type="email" autoComplete="username" required value={email} onChange={(e) => setEmail(e.target.value)} />
          </Field>
        )}
        <Field label="Password" error={error ?? undefined}>
          <Input ref={passwordRef} type="password" autoComplete="current-password" required value={password} onChange={(e) => setPassword(e.target.value)} />
        </Field>
        <Checkbox label="Stay signed in (password kept in the OS keychain)" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
        <Button type="submit" variant="accent" size="lg" full loading={busy} disabled={(!useKnown && !email) || !password || locked?.reason.kind === 'captchaRequired'}>
          {locked ? 'Unlock' : 'Sign in'}
        </Button>
      </form>
    </Card>
  );
}

/** A session ended while in use: locked, every task paused; the biometric check starts on your click. */
function Ended({ email }: { email: string }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function verify() {
    setBusy(true);
    setError(null);
    try {
      requested = true;
      await api.requestBiometric();
    } catch (e) {
      requested = false;
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card className="p-8">
      <span className="mb-5 block h-px w-10 bg-accent" aria-hidden="true" />
      <div className="flex items-center justify-between gap-3">
        <h2 className="font-display text-4xl font-bold uppercase leading-none text-hi">Session ended</h2>
        <Lock className="h-6 w-6 text-gold-ink" aria-hidden="true" />
      </div>
      <p className="mt-3 text-sm leading-relaxed text-md">{lockMessage({ kind: 'biometricRequired' })}</p>
      <p className="mt-2 text-xs text-lo">
        Signed in as <span className="font-semibold text-md">{email}</span>. Nothing opens until you click: the check runs on BRAIN&apos;s site in your browser.
      </p>
      <Button className="mt-6" variant="accent" size="lg" full loading={busy} onClick={verify}>
        {!busy ? <Fingerprint className="h-4 w-4" aria-hidden="true" /> : null} Verify with biometrics
      </Button>
      {error ? <Callout tone="danger" className="mt-4" title="Problem">{error}</Callout> : null}
    </Card>
  );
}

function Biometric({ email }: { email: string }) {
  // Opened already: you asked for this check (Verify).
  const [opened, setOpened] = useState(requested);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // You just clicked Sign in at a fresh launch: open the link BRAIN gave for it. Otherwise it waits
  // for the Open button.
  useEffect(() => {
    if (sessionSeen || opened) return;
    api
      .openBiometric()
      .then(() => setOpened(true))
      .catch(() => undefined);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // Once the browser is open, ask BRAIN every few seconds whether the check is complete.
  useEffect(() => {
    if (!opened) return;
    let stop = false;
    const tick = async () => {
      if (stop) return;
      setChecking(true);
      try {
        await api.completeBiometric();
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setChecking(false);
      }
      if (!stop) timer = setTimeout(tick, 4000);
    };
    let timer = setTimeout(tick, 1500);
    return () => {
      stop = true;
      clearTimeout(timer);
    };
  }, [opened]);

  return (
    <Card className="p-8">
      <span className="mb-5 block h-px w-10 bg-accent" aria-hidden="true" />
      <div className="flex items-center justify-between gap-3">
        <h2 className="font-display text-4xl font-bold uppercase leading-none text-hi">Biometric check</h2>
        <Fingerprint className="h-6 w-6 text-accent-ink" aria-hidden="true" />
      </div>
      <p className="mt-3 text-sm leading-relaxed text-md">
        BRAIN asks <span className="font-semibold text-hi">{email}</span> to confirm their identity. The check runs on BRAIN&apos;s site in your browser; Pitwall never sees the images.
      </p>
      <ol className="mt-6 grid gap-3">
        <li className="flex items-center justify-between gap-3 border border-border p-3">
          <span className="text-sm text-md"><span className="mr-2 font-data text-lo">1</span>Open the check in your browser</span>
          <Button variant="accent" size="sm" onClick={async () => { await api.openBiometric(); setOpened(true); }}>
            <ExternalLink className="h-4 w-4" aria-hidden="true" /> Open
          </Button>
        </li>
        <li className="flex items-center justify-between gap-3 border border-border p-3">
          <span className="text-sm text-md"><span className="mr-2 font-data text-lo">2</span>Pitwall continues by itself when you finish</span>
          {opened ? <Badge variant={checking ? 'accent' : 'neutral'}>{checking ? 'Checking' : 'Waiting'}</Badge> : <Badge>Next</Badge>}
        </li>
      </ol>
      {error ? <Callout tone="danger" className="mt-4" title="Problem">{error}</Callout> : null}
      <Button className="mt-6" variant="ghost" size="sm" onClick={() => api.cancelBiometric()}>
        Cancel
      </Button>
    </Card>
  );
}
