import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Card, Field, NativeSelect, Skeleton, cn } from '@pitwall/ui';
import { Brain, Search, Sigma } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type OperatorAudit, type OperatorRef, type OperatorReference, type OperatorStanding, type OperatorSubmission } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { fmtTime } from '../mission/shared';

type ScopeFilter = '' | 'REGULAR' | 'COMBO' | 'SELECTION';
type UseFilter = 'all' | 'used' | 'withheld' | 'missing';

/** How an operator's access reads, in a badge. */
const ACCESS: Record<OperatorRef['access'], { label: string; variant: 'neutral' | 'success' | 'accent' | 'danger' | 'gold' } | null> = {
  open: null,
  confirmed: { label: 'yours', variant: 'success' },
  on: { label: 'turned on', variant: 'accent' },
  denied: { label: 'refused by BRAIN', variant: 'danger' },
  off: { label: 'turned off', variant: 'neutral' },
  gone: { label: 'no longer listed', variant: 'neutral' },
};

const SCOPES: [ScopeFilter, string][] = [
  ['', 'All'],
  ['REGULAR', 'Regular'],
  ['COMBO', 'Combo'],
  ['SELECTION', 'Selection'],
];

/**
 * The operators this account lists, as its catalog fetch stored them: every one BRAIN's list sends
 * for this account is usable, unless BRAIN refused it in a simulation or you turned it off. Pitwall
 * bundles BRAIN's full reference catalog for the definitions and the usage rules; an operator of
 * the reference that your account's list does not include is shown under "Not in your account"
 * and never used. Each one shows the parameters a call must give (a placeholder default such as
 * `nth = k` counts as required), the ones given by name, how Pitwall writes it (the forms the
 * Ladder and the generators use), and what BRAIN said in this account's own failed simulations.
 */
export function Operators() {
  const [ref, setRef] = useState<OperatorReference | null>(null);
  const [scope, setScope] = useRemembered<ScopeFilter>('data.operators.scope', '');
  const [query, setQuery] = useState('');
  const [use, setUse] = useRemembered<UseFilter>('data.operators.use', 'all');
  const [busy, setBusy] = useState(false);
  const load = () => api.operatorReference().then(setRef).catch((e) => toast.error(errorMessage(e)));
  useEffect(() => {
    load();
  }, []);

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (use === 'missing') return [];
    return (ref?.operators ?? []).filter(
      (o) =>
        (!scope || o.scopes.length === 0 || o.scopes.includes(scope)) &&
        (use === 'all' || (use === 'used') === o.usable) &&
        (!q || `${o.name} ${o.category ?? ''} ${o.description ?? ''}`.toLowerCase().includes(q)),
    );
  }, [ref, scope, query, use]);
  const withheld = (ref?.operators ?? []).filter((o) => !o.usable).length;
  const missing = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (ref?.notListed ?? []).filter(
      (o) => (!scope || o.scopes.includes(scope)) && (!q || `${o.name} ${o.category} ${o.description}`.toLowerCase().includes(q)),
    );
  }, [ref, scope, query]);
  const choose = async (o: OperatorRef, choice: boolean | null) => {
    setBusy(true);
    try {
      setRef(await api.operatorAccess(o.name, choice));
      toast.success(choice === true ? `${o.name} is used from the next draft on` : choice === false ? `${o.name} is never used` : `${o.name}: Pitwall decides again`, { id: 'operator-access' });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'operator-access' });
    } finally {
      setBusy(false);
    }
  };
  const byCategory = useMemo(() => {
    const m = new Map<string, typeof shown>();
    for (const o of shown) {
      const k = o.category ?? 'Other';
      m.set(k, [...(m.get(k) ?? []), o]);
    }
    return [...m.entries()];
  }, [shown]);
  const count = (s: ScopeFilter) => (ref?.operators ?? []).filter((o) => !s || o.scopes.includes(s)).length;
  const learnedCount = (ref?.learned.length ?? 0) + (ref?.refusals.length ?? 0) + (ref?.quoting.length ?? 0);

  const forget = async () => {
    setBusy(true);
    try {
      await api.operatorForgetLearned();
      toast.success('Forgotten: the checks follow the definitions alone until BRAIN says otherwise', { id: 'operators-forget' });
      await load();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'operators-forget' });
    } finally {
      setBusy(false);
    }
  };

  if (!ref) return <Skeleton className="h-64" />;
  if (ref.operators.length === 0) {
    return (
      <Card className="p-5">
        <p className="text-sm text-md">No operators are stored yet. Fetch the catalog (Overview → Sync everything, or a scope's catalog): Pitwall uses only the operators your account&apos;s list includes. The bundled reference gives definitions and usage rules, never access.</p>
      </Card>
    );
  }

  return (
    <div className="grid gap-4">
      <Card className="p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h2 className="flex items-center gap-2 font-display text-xl font-bold uppercase tracking-wide text-hi">
              <Sigma className="h-5 w-5 text-accent-ink" aria-hidden="true" /> Your operators
            </h2>
            <p className="mt-0.5 text-xs text-lo">
              From your account&apos;s catalog: every operator BRAIN lists for your account is used, unless BRAIN refused it in a simulation or you turned it off. The bundled reference ({(ref.operators.length + ref.notListed.length).toString()} operators) gives each one its usage rules; the ones your list does not include are never used. Every generator, template and AI draft is checked against these before it reaches BRAIN.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Expression type">
            {SCOPES.map(([value, label]) => (
              <Button key={label} size="sm" variant={scope === value ? 'accent' : 'ghost'} onClick={() => setScope(value)}>
                {label} <span className="font-data text-[10px] opacity-70">{count(value)}</span>
              </Button>
            ))}
          </div>
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-1" role="group" aria-label="Used in this account">
          {([
            ['all', 'All', ref.operators.length],
            ['used', 'Used here', ref.operators.length - withheld],
            ['withheld', 'Not used here', withheld],
            ['missing', 'Not in your account', ref.notListed.length],
          ] as [UseFilter, string, number][]).map(([value, label, n]) => (
            <Button key={value} size="sm" variant={use === value ? 'accent' : 'ghost'} onClick={() => setUse(value)}>
              {label} <span className="font-data text-[10px] opacity-70">{n}</span>
            </Button>
          ))}
        </div>
        <label className="relative mt-3 block">
          <Search className="pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-lo" aria-hidden="true" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search operators by name, category or description"
            className="w-full border border-border bg-surface-2 py-1.5 pl-7 pr-2 font-body text-sm text-hi outline-none focus:border-accent"
          />
        </label>
      </Card>

      <OperatorAuditCard />

      {learnedCount ? (
        <Card className="p-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0">
              <h3 className="flex items-center gap-2 text-sm font-semibold text-hi">
                <Brain className="h-4 w-4 text-gold-ink" aria-hidden="true" /> Learned from BRAIN
              </h3>
              <p className="mt-0.5 text-xs text-lo">What BRAIN said in your own failed simulations. The checks apply it from then on, so the same failure is not repeated.</p>
            </div>
            <Button size="sm" variant="ghost" disabled={busy} onClick={forget} title="Forget these rules (after BRAIN changed an operator, for example)">
              Forget
            </Button>
          </div>
          <ul className="mt-3 grid gap-1.5 md:grid-cols-2">
            {ref.learned.map((l) => (
              <li key={`p-${l.operator}-${l.param}`} className="grid gap-0.5 border border-border p-2">
                <span className="flex flex-wrap items-center gap-1.5">
                  <code className="font-data text-xs text-hi">{l.operator}</code>
                  <Badge variant="gold">{l.byName ? `${l.param}= by name` : `${l.param} required`}</Badge>
                  <span className="ml-auto text-[10px] text-lo">{fmtTime(l.at)}</span>
                </span>
                <span className="truncate text-[11px] text-lo" title={l.message}>{l.message}</span>
              </li>
            ))}
            {ref.quoting.map((q) => (
              <li key={`q-${q.operator}-${q.param}`} className="grid gap-0.5 border border-border p-2">
                <span className="flex flex-wrap items-center gap-1.5">
                  <code className="font-data text-xs text-hi">{q.operator}</code>
                  <Badge variant="accent">{q.quoted ? `${q.param}="…" quoted` : `${q.param}=… bare`}</Badge>
                  <span className="ml-auto text-[10px] text-lo">{fmtTime(q.at)}</span>
                </span>
                <span className="truncate text-[11px] text-lo" title={q.message}>{q.message}</span>
              </li>
            ))}
            {ref.refusals.map((r) => (
              <li key={`r-${r.operator}-${r.keyword}-${r.value}`} className="grid gap-0.5 border border-border p-2">
                <span className="flex flex-wrap items-center gap-1.5">
                  <code className="font-data text-xs text-hi">{r.operator}</code>
                  <Badge variant="danger">{`${r.keyword}=${r.value} refused`}</Badge>
                  <span className="ml-auto text-[10px] text-lo">{fmtTime(r.at)}</span>
                </span>
                <span className="truncate text-[11px] text-lo" title={r.message}>{r.message}</span>
              </li>
            ))}
          </ul>
        </Card>
      ) : null}

      {use === 'missing' ? <NotListed ops={missing} /> : null}
      {use !== 'missing' && byCategory.length === 0 ? <p className="text-sm text-md">No operator matches.</p> : null}
      {byCategory.map(([category, ops]) => (
        <Card key={category} className="p-4">
          <h3 className="mb-2 text-xs font-semibold uppercase tracking-widest text-lo">
            {category} <span className="font-data">{ops.length}</span>
          </h3>
          <ul className="grid gap-1.5 lg:grid-cols-2">
            {ops.map((o) => (
              <li key={o.name} className={cn('grid min-w-0 gap-1 border p-2', o.learned.length ? 'border-gold/40' : 'border-border', !o.usable && 'bg-s2/60')}>
                <span className="flex flex-wrap items-center gap-1.5">
                  <code className={cn('font-data text-sm', o.usable ? 'text-hi' : 'text-lo line-through decoration-1')}>{o.name}</code>
                  {o.scopes.map((s) => (
                    <Badge key={s} variant="neutral">{s.toLowerCase()}</Badge>
                  ))}
                  {ACCESS[o.access] ? (
                    <span title={o.accessNote ?? undefined}>
                      <Badge variant={ACCESS[o.access]!.variant}>{ACCESS[o.access]!.label}</Badge>
                    </span>
                  ) : null}
                  <span className="ml-auto flex gap-1">
                    {!o.usable ? (
                      <Button size="sm" variant="ghost" disabled={busy} onClick={() => choose(o, true)} title="Your account has this operator: use it in drafts, templates and campaigns">
                        Turn on
                      </Button>
                    ) : (
                      <Button size="sm" variant="ghost" disabled={busy} onClick={() => choose(o, false)} title="Never use this operator in this account">
                        Turn off
                      </Button>
                    )}
                    {o.access === 'on' || o.access === 'off' ? (
                      <Button size="sm" variant="ghost" disabled={busy} onClick={() => choose(o, null)} title="Let Pitwall decide again: used while BRAIN lists it for your account and has not refused it">
                        Auto
                      </Button>
                    ) : null}
                  </span>
                </span>
                {!o.usable && o.accessNote ? <span className="text-[11px] text-gold-ink">Not used: {o.accessNote}.</span> : null}
                {o.definition ? <code className="block break-all font-data text-[11px] text-md">{o.definition}</code> : null}
                <span className="flex flex-wrap gap-1 text-[11px]">
                  {o.required.length ? <span className="text-md">needs <b className="font-data text-hi">{o.required.join(', ')}</b>{o.variadic ? ', …' : ''}</span> : null}
                  {o.byName.length ? <span className="text-lo">· by name: <span className="font-data">{o.byName.join(', ')}</span></span> : null}
                  {o.learned.length ? <span className="text-gold-ink">· BRAIN asked for {o.learned.join(', ')}</span> : null}
                </span>
                {o.description ? <span className="line-clamp-2 text-[11px] text-lo" title={o.description}>{o.description}</span> : null}
                {o.forms.length ? (
                  <span className="text-[11px] text-lo" title={o.forms.join('\n')}>
                    Used as {o.how ? <span className="text-md">{o.how}</span> : null}: <code className="break-all font-data text-mid">{o.forms[0]}</code>
                    {o.forms.length > 1 ? <span> +{o.forms.length - 1} more</span> : null}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        </Card>
      ))}
    </div>
  );
}

/** Operators of the bundled reference that BRAIN's list for this account does not include. */
function NotListed({ ops }: { ops: OperatorReference['notListed'] }) {
  if (ops.length === 0) {
    return (
      <Card className="p-4">
        <p className="text-sm text-md">Your account&apos;s list includes every operator of the reference that matches.</p>
      </Card>
    );
  }
  return (
    <Card className="p-4">
      <h3 className="text-sm font-semibold text-hi">Not in your account: {ops.length}</h3>
      <p className="mt-0.5 text-xs text-lo">In BRAIN&apos;s reference catalog but not in the list BRAIN sent for your account (a level or role you do not have yet). Pitwall never uses them; the next catalog fetch picks one up once BRAIN lists it.</p>
      <ul className="mt-3 grid gap-1.5 lg:grid-cols-2">
        {ops.map((o) => (
          <li key={o.name} className="grid min-w-0 gap-1 border border-border bg-s2/60 p-2">
            <span className="flex flex-wrap items-center gap-1.5">
              <code className="font-data text-sm text-lo">{o.name}</code>
              <Badge variant="neutral">{o.category}</Badge>
              {o.scopes.map((s) => (
                <Badge key={s} variant="neutral">{s.toLowerCase()}</Badge>
              ))}
            </span>
            <code className="block break-all font-data text-[11px] text-md">{o.definition}</code>
            {o.description ? <span className="line-clamp-2 text-[11px] text-lo" title={o.description}>{o.description}</span> : null}
          </li>
        ))}
      </ul>
    </Card>
  );
}

/**
 * The quarter's operator audit: which operators your alphas submitted this quarter use (regular,
 * selection, combo) and which you have not used yet (Genius counts distinct operators; the Operator
 * Ladder can run only those), with your best and usual operators.
 */
function OperatorAuditCard() {
  const [s, setS] = useState<OperatorStanding | null>(null);
  const [quarter, setQuarter] = useState('');
  const [past, setPast] = useState<OperatorAudit | null>(null);
  const [operator, setOperator] = useState('');
  const [matches, setMatches] = useState<OperatorSubmission[] | null>(null);
  const [problem, setProblem] = useState('');
  const [open, setOpen] = useState(false);
  useEffect(() => {
    api.operatorStanding().then(setS).catch(() => setS(null));
  }, []);
  const currentQuarter = s?.audit.quarter;
  const chosenQuarter = quarter || currentQuarter;
  useEffect(() => {
    setPast(null);
    setProblem('');
    if (!quarter || quarter === currentQuarter) return;
    let active = true;
    api.operatorQuarter(quarter).then((audit) => { if (active) setPast(audit); })
      .catch((error) => { if (active) setProblem(errorMessage(error)); });
    return () => { active = false; };
  }, [quarter, currentQuarter]);
  useEffect(() => {
    setMatches(null);
    if (!chosenQuarter || !operator) return;
    let active = true;
    api.operatorSubmissions(chosenQuarter, operator).then((list) => { if (active) setMatches(list); })
      .catch((error) => { if (active) setProblem(errorMessage(error)); });
    return () => { active = false; };
  }, [chosenQuarter, operator]);

  if (!s) return null;
  const historical = !!quarter && quarter !== currentQuarter;
  const a = historical ? past : s.audit;
  const [year, season] = s.audit.quarter.split('Q').map(Number);
  const quarters = Array.from({ length: 12 }, (_, count) => {
    const ordinal = year * 4 + season - 1 - count;
    return `${Math.floor(ordinal / 4)}Q${ordinal % 4 + 1}`;
  });
  const byCategory = new Map<string, string[]>();
  for (const o of a?.unused ?? []) byCategory.set(o.category ?? 'Other', [...(byCategory.get(o.category ?? 'Other') ?? []), o.name]);
  return (
    <Card className="p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="text-sm font-semibold text-hi">{chosenQuarter} operator audit{a ? ` · ${a.used.length} used${a.complete ? ` · ${a.unused.length} unused` : ''}` : ''}</h3>
          {a ? <p className="mt-0.5 text-xs text-lo">{a.alphas} synced alpha(s) submitted since {a.since}. {historical ? 'Historical counts use the locally synced submissions.' : a.complete ? '' : 'Refresh quarter operators in Ladder or Portfolio to verify unused operators.'}</p> : null}
        </div>
        <Field label="Submission quarter">
          <NativeSelect value={chosenQuarter} onChange={(e) => { setQuarter(e.target.value); setOperator(''); }}>
            {quarters.map((label) => <option key={label} value={label}>{label}{label === currentQuarter ? ' · current' : ''}</option>)}
          </NativeSelect>
        </Field>
        <Button size="sm" variant="ghost" onClick={() => setOpen(!open)}>{open ? 'Less' : 'Show them'}</Button>
      </div>
      {problem ? <p className="mt-2 text-xs text-danger-ink" role="alert">{problem}</p> : null}
      {!a && !problem ? <p className="mt-2 text-xs text-lo" role="status">Reading locally synced submissions…</p> : null}
      {a ? <>
      <div className="mt-2 grid gap-3 text-[11px] md:grid-cols-3">
        <div>
          <div className="text-[10px] font-semibold uppercase tracking-widest text-lo">Used in this quarter</div>
          <div className="mt-1 flex flex-wrap gap-1">
            {a.used.slice(0, open ? a.used.length : 12).map((o) => (
              <button className={cn('ah-focus-ring border border-border px-1.5 py-0.5 font-data', operator === o.name ? 'text-accent-ink' : 'text-mid')}
                type="button" key={o.name} aria-pressed={operator === o.name}
                title={`${o.regular} regular · ${o.selection} selection · ${o.combo} combo`}
                onClick={() => { setProblem(''); setOperator((old) => old === o.name ? '' : o.name); }}>
                {o.name} ×{o.regular + o.selection + o.combo}
              </button>
            ))}
            {!a.used.length ? <span className="text-lo">No synced usage.</span> : null}
          </div>
        </div>
        <div>
          <div className="text-[10px] font-semibold uppercase tracking-widest text-lo">Your best (average fitness)</div>
          <p className="mt-1 font-data text-mid">{s.best.filter((b) => b.ranked).slice(0, 8).map((b) => `${b.name} ${b.fitness.toFixed(2)} (${b.alphas})`).join(' · ') || 'no operator in 20 of your alphas yet'}</p>
        </div>
        <div>
          <div className="text-[10px] font-semibold uppercase tracking-widest text-lo">Your usual structure</div>
          <p className="mt-1 font-data text-mid">{s.primary.slice(0, 3).map((p) => p.name).join(', ') || '—'} around {s.secondary.slice(0, 3).map((p) => p.name).join(', ') || '—'}</p>
        </div>
      </div>
      {operator ? <div className="mt-3 border-t border-border pt-2">
        <h4 className="font-data text-xs text-hi">{operator} · {matches?.length ?? '…'} alpha(s)</h4>
        <ul className="mt-1 max-h-48 overflow-auto text-xs">
          {(matches ?? []).map((item) => <li key={item.alphaId} className="flex flex-wrap items-center gap-2 py-0.5">
            <Button size="sm" variant="ghost" onClick={() => void api.openInBrain(item.alphaId).catch((error) => toast.error(errorMessage(error)))}>{item.alphaId}</Button>
            <span className="text-lo">{item.date}</span>
            <span className="text-hi">{item.parts.join(' · ')}</span>
          </li>)}
        </ul>
      </div> : null}
      {open && a.complete ? (
        <div className="mt-3 grid gap-1 text-[11px]">
          <div className="text-[10px] font-semibold uppercase tracking-widest text-lo">Not used yet, by category</div>
          {[...byCategory].map(([cat, names]) => (
            <p key={cat}><span className="text-lo">{cat}:</span> <span className="font-data text-hi">{names.join(', ')}</span></p>
          ))}
        </div>
      ) : null}
      </> : null}
    </Card>
  );
}
