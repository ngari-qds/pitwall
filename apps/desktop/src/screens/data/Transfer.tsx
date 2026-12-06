import { useEffect, useState } from 'react';
import { Badge, Button, Card, EmptyState, Field, NativeSelect, Skeleton } from '@pitwall/ui';
import { ArrowRight, Plane, Play } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type ManualRequest, type ScopeStatus, type TransferCandidate, type TransferStudy } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';

const short = (s: string) => s.replace(/^EQUITY·/, '');

/**
 * Transfer Studies: the exact fields two scopes share (another region, or the other delay), per
 * dataset, and which of your alphas could move as they are. BRAIN's strongest robustness signal is
 * an idea that travels; this says, before any simulation, where it can.
 */
export function Transfer({ scopes }: { scopes: ScopeStatus[] }) {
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
  if (withFields.length < 2) return <EmptyState title="Two scopes with fields needed" body="Fetch the catalog's fields for at least two scopes (Overview or Scopes tab); the comparison is local and free." />;
  const options = withFields.map((s) => (
    <option key={s.label} value={s.label}>
      {short(s.label)} · {s.fields} fields
    </option>
  ));
  return (
    <div className="grid gap-4">
    <CarryWinners />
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
function CarryWinners() {
  const [plan, setPlan] = useState<TransferCandidate[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const key = (c: TransferCandidate) => `${c.alphaId}>${c.to}`;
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
  async function send() {
    if (!plan) return;
    const picked = plan.filter((_, i) => chosen.has(i));
    setBusy(true);
    try {
      const requests: ManualRequest[] = picked.map((c) => ({ expression: c.expression, settings: c.settings, label: `transfer ${c.alphaId} → ${c.to}`, kind: 'REGULAR' }));
      const q = await api.simQueue(requests, false);
      const sent = q.filter((x) => x.trialId).length;
      const refused = q.filter((x) => x.error);
      toast.success(`${sent} move(s) queued${refused.length ? ` · ${refused.length} not sent: ${refused[0].error}` : ''}`, { duration: 9000 });
      setChosen(new Set());
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card className="min-w-0 p-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <h3 className="font-display text-sm font-bold uppercase tracking-wide text-hi">Carry your winners</h3>
          <p className="mt-0.5 text-[11px] leading-relaxed text-lo">Your passing alphas, in each other region where every field they read is listed — ranked by how your past moves between those regions went. Nothing is sent until you press Simulate.</p>
        </div>
        <span className="flex items-center gap-2">
          <Button size="sm" variant="outline" loading={busy && !plan} onClick={() => void find()}>
            <Plane className="h-3.5 w-3.5" aria-hidden="true" /> {plan ? 'Find again' : 'Find moves'}
          </Button>
          {plan?.length ? (
            <Button size="sm" variant="accent" loading={busy && !!plan} disabled={!chosen.size} onClick={() => void send()}>
              <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate {chosen.size}
            </Button>
          ) : null}
        </span>
      </div>
      {plan && !plan.length ? <p className="mt-3 text-xs text-lo">No move to propose: no passing alpha has every field listed in another region you may use, or each is there already. Sync more scopes&apos; fields on the Data screen.</p> : null}
      {plan?.length ? (
        <ul className="mt-3 grid max-h-80 min-w-0 gap-1 overflow-y-auto pr-1">
          {plan.map((c, i) => (
            <li key={key(c)} className="min-w-0 border border-border px-2.5 py-1.5">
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
