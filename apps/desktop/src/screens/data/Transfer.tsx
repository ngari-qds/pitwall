import { useEffect, useRef, useState } from 'react';
import { Badge, Button, Card, EmptyState, Field, NativeSelect, Skeleton } from '@pitwall/ui';
import { ArrowRight, Plane, Play } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type ManualRequest, type Queued, type ScopeStatus, type TransferCandidate, type TransferStudy } from '../../ipc';
import { remember } from '../../lib/kept';
import { openQueue } from '../../lib/intent';
import { useRemembered } from '../../lib/useRemembered';
import { FieldRoutes } from './FieldRoutes';

const short = (s: string) => s.replace(/^EQUITY·/, '');

/**
 * Transfer Studies: the exact fields two scopes share (another region, or the other delay), per
 * dataset, and which of your alphas could move as they are. BRAIN's strongest robustness signal is
 * an idea that travels; this says, before any simulation, where it can.
 */
export function Transfer({ scopes, accountId }: { scopes: ScopeStatus[]; accountId: string }) {
  const withFields = scopes.filter((s) => s.fields > 0);
  const [from, setFrom] = useRemembered<string>('data.transfer.from', withFields[0]?.label ?? '');
  const [to, setTo] = useRemembered<string>('data.transfer.to', withFields.find((s) => s.scope.region !== withFields[0]?.scope.region)?.label ?? withFields[1]?.label ?? '');
  const [study, setStudy] = useState<TransferStudy | null>(null);
  useEffect(() => {
    if (!from || !to || from === to) {
      setStudy(null);
      return;
    }
    let live = true;
    setStudy(null);
    api
      .transferStudy(from, to)
      .then((t) => live && setStudy(t))
      .catch((e) => toast.error(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [from, to]);
  if (withFields.length < 2) return <div className="grid gap-4">
    <FieldRoutes scopes={withFields} />
    <EmptyState title="Two scopes with fields needed" body="Sync another scope to compare coverage and alpha portability." />
  </div>;
  const options = withFields.map((s) => (
    <option key={s.label} value={s.label}>
      {short(s.label)} · {s.fields} fields
    </option>
  ));
  return (
    <div className="grid gap-4">
    <FieldRoutes scopes={withFields} />
    <CarryWinners accountId={accountId} />
    <Card className="p-5">
      <div className="grid items-end gap-3 md:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)]">
        <Field label="From">
          <NativeSelect value={from} onChange={(e) => setFrom(e.target.value)}>
            {options}
          </NativeSelect>
        </Field>
        <ArrowRight className="mb-3 hidden h-4 w-4 text-lo md:block" aria-hidden="true" />
        <Field label="To">
          <NativeSelect value={to} onChange={(e) => setTo(e.target.value)}>
            {options}
          </NativeSelect>
        </Field>
      </div>
      {from === to ? <p className="mt-4 text-sm text-lo">Choose two different scopes.</p> : null}
      {from !== to && !study ? <Skeleton className="mt-4 h-40" /> : null}
      {study ? (
        <div className="mt-5 grid gap-4">
          <div className="flex flex-wrap gap-2">
            <Badge variant="success">{study.both} fields in both</Badge>
            <Badge variant="neutral">{study.onlyFrom} only in {short(study.from)}</Badge>
            <Badge variant="neutral">{study.onlyTo} only in {short(study.to)}</Badge>
            <Badge variant={study.portableAlphas.length ? 'accent' : 'neutral'}>{study.portableAlphas.length} of your alphas could move as they are</Badge>
          </div>
          {study.portableAlphas.length ? <p className="break-words font-data text-xs text-md">{study.portableAlphas.join(', ')}</p> : null}
          <ul className="grid gap-2 md:grid-cols-2 xl:grid-cols-3">
            {study.datasets.map((d) => {
              const total = d.both + d.onlyFrom + d.onlyTo || 1;
              return (
                <li key={d.datasetId} className="grid gap-1.5 border border-border p-3">
                  <span className="flex items-center justify-between gap-2">
                    <span className="break-all font-data text-xs text-hi">{d.datasetId}</span>
                    <span className="font-data text-[10px] text-lo">
                      {d.both}/{total}
                    </span>
                  </span>
                  <span className="flex h-1.5 bg-s2" aria-hidden="true">
                    <span className="block h-full bg-success" style={{ width: `${(d.both / total) * 100}%` }} />
                    <span className="block h-full bg-border-hi" style={{ width: `${(d.onlyFrom / total) * 100}%` }} />
                  </span>
                  {d.shared.length ? <span className="break-words font-data text-[10px] text-md">{d.shared.slice(0, 8).join(', ')}{d.shared.length > 8 ? '…' : ''}</span> : <span className="text-[11px] text-lo">nothing shared</span>}
                </li>
              );
            })}
          </ul>
        </div>
      ) : null}
    </Card>
    </div>
  );
}

/**
 * Carry your winners: every regular alpha of yours that passes, proposed in each other region you
 * may use (same delay) where every field it reads is listed, ranked by how such moves have gone for
 * you before. Nothing is sent until you tick and press Simulate; each move is one simulation.
 */
type TransferRun = { items: TransferCandidate[]; outcomes: Record<string, Queued> };
const moveKey = (item: TransferCandidate) => `${item.alphaId}>${item.to}`;

function CarryWinners({ accountId }: { accountId: string }) {
  const [plan, setPlan] = useState<TransferCandidate[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const journalKey = `data.transfer.experiment.${accountId}`;
  const [journal, setJournal] = useRemembered<TransferRun | null>(journalKey, null);
  const [sending, setSending] = useState(false);
  const stop = useRef(false);
  useEffect(() => () => { stop.current = true; }, []);
  const save = (value: TransferRun | null) => {
    remember(journalKey, value);
    setJournal(value);
  };
  async function find() {
    setBusy(true);
    try {
      const p = await api.transferPlan(60);
      setPlan(p);
      // The likeliest third start ticked.
      setChosen(new Set(p.map((_, i) => i).filter((i) => i < Math.max(1, Math.ceil(p.length / 3)))));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function send(run: TransferRun, retryErrors = false) {
    stop.current = false;
    setSending(true);
    const outcomes = { ...run.outcomes };
    save(run);
    try {
      for (const candidate of run.items) {
        if (stop.current) break;
        const key = moveKey(candidate);
        const previous = outcomes[key];
        if (previous && (!retryErrors || !previous.error)) continue;
        const request: ManualRequest = { expression: candidate.expression, settings: candidate.settings, label: `transfer ${candidate.alphaId} → ${candidate.to}`, kind: 'REGULAR' };
        const [result] = await api.simQueue([request], false);
        if (!result) throw new Error('The queue returned no result for this move. Resume to reconcile it.');
        outcomes[key] = result;
        save({ items: run.items, outcomes: { ...outcomes } });
      }
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSending(false);
    }
  }
  const outstanding = journal?.items.filter((item) => !journal.outcomes[moveKey(item)]).length ?? 0;
  const refused = journal?.items.filter((item) => journal.outcomes[moveKey(item)]?.error) ?? [];
  return (
    <Card className="min-w-0 p-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <h3 className="font-display text-sm font-bold uppercase tracking-wide text-hi">Carry your winners</h3>
          <p className="mt-0.5 text-[11px] leading-relaxed text-lo">Your passing alphas, in each other region where every field they read is listed — ranked by how your past moves between those regions went. Nothing is sent until you press Simulate.</p>
        </div>
        <span className="flex items-center gap-2">
          <Button size="sm" variant="outline" loading={busy} disabled={sending} onClick={() => void find()}>
            <Plane className="h-3.5 w-3.5" aria-hidden="true" /> {plan ? 'Find again' : 'Find moves'}
          </Button>
          {plan?.length ? (
            <Button size="sm" variant="accent" disabled={!chosen.size || busy || sending || Boolean(journal)} onClick={() => void send({ items: plan.filter((_, i) => chosen.has(i)), outcomes: {} })}>
              <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate {chosen.size}
            </Button>
          ) : null}
        </span>
      </div>
      {journal ? <div className="mt-2 grid gap-2 rounded border border-border bg-s2 p-2">
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="font-semibold text-hi">Transfer experiment</span>
          <Badge variant="success">{journal.items.length - outstanding - refused.length} staged or reused</Badge>
          <Badge variant="neutral">{outstanding} waiting</Badge>
          {refused.length ? <Badge variant="danger">{refused.length} refused</Badge> : null}
          {sending ? <Button size="sm" variant="outline" onClick={() => { stop.current = true; }}>Pause staging</Button> : null}
          {!sending && outstanding ? <Button size="sm" variant="accent" onClick={() => void send(journal)}>Resume staging</Button> : null}
          {!sending && refused.length ? <Button size="sm" variant="outline" onClick={() => void send(journal, true)}>Retry refusals</Button> : null}
          {!sending ? <Button size="sm" variant="ghost" onClick={() => save(null)}>Clear staging record</Button> : null}
          <Button size="sm" variant="ghost" onClick={() => openQueue('workbench')}>Open simulation queue</Button>
        </div>
        {refused.map((item) => <p key={moveKey(item)} className="text-xs text-danger-ink">{item.alphaId} → {short(item.to)} · {journal.outcomes[moveKey(item)]?.error}</p>)}
      </div> : null}
      {plan && !plan.length ? <p className="mt-3 text-xs text-lo">No move to propose: no passing alpha has every field listed in another region you may use, or each is there already. Sync more scopes&apos; fields on the Data screen.</p> : null}
      {plan?.length ? (
        <ul className="mt-3 grid max-h-80 min-w-0 gap-1 overflow-y-auto pr-1">
          {plan.map((c, i) => (
            <li key={moveKey(c)} className="min-w-0 border border-border px-2.5 py-1.5">
              <label className="flex min-w-0 cursor-pointer items-start gap-2">
                <input
                  type="checkbox"
                  className="mt-0.5 shrink-0"
                  checked={chosen.has(i)}
                  onChange={(e) =>
                    setChosen((s) => {
                      const n = new Set(s);
                      if (e.target.checked) n.add(i);
                      else n.delete(i);
                      return n;
                    })
                  }
                />
                <span className="grid min-w-0 flex-1 gap-0.5">
                  <span className="flex min-w-0 flex-wrap items-center gap-1.5 text-[11px]">
                    <span className="font-data text-hi">{c.alphaId}</span>
                    <span className="text-lo">{short(c.from)}</span>
                    <ArrowRight className="h-3 w-3 text-lo" aria-hidden="true" />
                    <span className="text-hi">{short(c.to)}</span>
                    <Badge variant={c.rate >= 0.6 ? 'success' : c.rate >= 0.4 ? 'neutral' : 'gold'} title={c.tried ? `${c.tried} past move(s) between these regions` : 'No past move between these regions: an even bet'}>
                      {Math.round(c.rate * 100)}% {c.tried ? `of ${c.tried}` : 'untried'}
                    </Badge>
                    {c.sourceSharpe != null ? <span className="font-data text-lo">Sharpe {c.sourceSharpe.toFixed(2)}</span> : null}
                  </span>
                  <code className="truncate font-data text-[10px] text-md" title={c.expression}>
                    {c.expression}
                  </code>
                </span>
              </label>
            </li>
          ))}
        </ul>
      ) : null}
    </Card>
  );
}
