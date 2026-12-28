import { useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect, cn } from '@pitwall/ui';
import { FlaskConical } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type ComboLab } from '../../ipc';

const WINDOWS = [
  { days: 252, label: 'one year' },
  { days: 504, label: 'two years' },
  { days: 756, label: 'three years' },
];

/**
 * The combo lab: a set of your submitted alphas combined by SuperAlpha-like weightings on their
 * daily PnL (equal, Sharpe-weighted, correlation-penalised, HRP), optionally each only from its
 * out-of-sample start as a component counts after submission. It costs no simulation and tells you
 * which weighting to try as a combo before you spend any.
 */
export function ComboLabTab({ region, delay }: { region: string; delay: number }) {
  const [category, setCategory] = useState('');
  const [top, setTop] = useState(20);
  const [days, setDays] = useState(504);
  const [categories, setCategories] = useState<string[]>([]);
  // The categories your live alphas use here.
  useEffect(() => {
    api
      .strategyOverview()
      .then((o) => setCategories(o.grid.cells.filter((c) => c.region === region && c.delay === delay && c.live > 0).map((c) => c.category)))
      .catch(() => setCategories([]));
  }, [region, delay]);
  const [osOnly, setOsOnly] = useState(false);
  const [lab, setLab] = useState<ComboLab | null>(null);
  const [chosen, setChosen] = useState(0);
  const [busy, setBusy] = useState(false);

  async function run() {
    setBusy(true);
    try {
      const l = await api.strategyComboLab({ region, delay, category: category || null, top, window: days, osOnly });
      setLab(l);
      setChosen(0);
      if (!l.combos.length) toast(`${l.members.length} alpha(s) with daily PnL here; the lab needs two or more.`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const best = lab?.combos[0];
  const max = Math.max(1e-9, ...(lab?.combos ?? []).map((c) => Math.max(c.sharpe, c.bestSingle)));
  const c = lab?.combos[chosen];
  const weights = c ? [...c.weights].sort((a, b) => b[1] - a[1]) : [];
  return (
    <div className="grid gap-4">
      <Card className="p-4">
        <div className="flex flex-wrap items-end gap-3">
          <Field label="Data category" className="w-44">
            <NativeSelect value={category} onChange={(e) => setCategory(e.target.value)}>
              <option value="">Any</option>
              {categories.map((x) => (
                <option key={x}>{x}</option>
              ))}
            </NativeSelect>
          </Field>
          <Field label="Best by Sharpe" className="w-28">
            <Input type="number" min={2} max={100} value={top} onChange={(e) => setTop(Math.max(2, Math.min(100, Number(e.target.value) || 2)))} />
          </Field>
          <Field label="Over" className="w-36">
            <NativeSelect value={days} onChange={(e) => setDays(Number(e.target.value))}>
              {WINDOWS.map((w) => (
                <option key={w.days} value={w.days}>
                  {w.label}
                </option>
              ))}
            </NativeSelect>
          </Field>
          <Checkbox className="min-h-11" label="Each from its OS start" checked={osOnly} onChange={(e) => setOsOnly(e.target.checked)} title="A SuperAlpha component counts only from its out-of-sample start" />
          <Button variant="accent" loading={busy} onClick={run}>
            <FlaskConical className="h-4 w-4" aria-hidden="true" /> Combine
          </Button>
          <span className="min-w-0 flex-1 text-[11px] text-lo">
            Your submitted alphas in {region} · D{delay}, combined on their daily PnL. No simulation is spent.
          </span>
        </div>
      </Card>
      {lab && lab.missingPnl.length ? (
        <Callout tone="gold">
          {lab.missingPnl.length} chosen alpha(s) have no daily PnL and are left out; fetch PnL on the Data screen.
        </Callout>
      ) : null}
      {lab && lab.combos.length ? (
        <div className="grid min-w-0 gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
          <Card className="min-w-0 p-4">
            <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">
              {lab.members.length} alphas · {lab.combos[0].days} days{lab.osOnly ? ' · each from its OS start' : ''} · best single Sharpe {best?.bestSingle.toFixed(2)}
            </p>
            <ul className="grid gap-1.5" role="radiogroup" aria-label="Weightings">
              {lab.combos.map((x, i) => (
                <li key={x.method}>
                  <button
                    type="button"
                    role="radio"
                    aria-checked={chosen === i}
                    onClick={() => setChosen(i)}
                    className={cn('ah-focus-ring grid w-full gap-1.5 border p-2.5 text-left', chosen === i ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
                  >
                    <span className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-sm text-hi">
                        {x.label} {i === 0 ? <Badge variant="accent">best</Badge> : null}
                      </span>
                      <span className="font-data text-xs text-md">
                        Sharpe <span className="text-hi">{x.sharpe.toFixed(2)}</span> · drawdown {(x.drawdown * 100).toFixed(1)}%
                      </span>
                    </span>
                    {/* Sharpe against the best single alpha, on one scale. */}
                    <span className="relative block h-1.5 bg-s2" aria-hidden="true">
                      <span className="absolute inset-y-0 left-0 bg-accent" style={{ width: `${(Math.max(0, x.sharpe) / max) * 100}%` }} />
                      <span className="absolute inset-y-[-3px] w-0.5 bg-[rgb(var(--twc-hi))]" style={{ left: `${(Math.max(0, x.bestSingle) / max) * 100}%` }} title="best single alpha" />
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            <p className="mt-2 text-[11px] text-lo">The mark on each bar is the best single alpha. A weighting worth a combo clears it clearly; correlation-penalised and HRP discount several copies of one idea.</p>
          </Card>
          <Card className="min-w-0 p-4">
            <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{c?.label} · weights</p>
            <ul className="grid max-h-[48vh] gap-1 overflow-y-auto pr-1">
              {weights.map(([id, w]) => {
                const m = lab.members.find((x) => x.alphaId === id);
                return (
                  <li key={id} className="grid grid-cols-[6.5rem_minmax(0,1fr)_3rem] items-center gap-2 text-xs">
                    <span className="truncate font-data text-hi" title={m?.categories.join(', ')}>
                      {id}
                    </span>
                    <span className="h-1.5 bg-s2">
                      <span className="block h-full bg-accent" style={{ width: `${(w / (weights[0]?.[1] || 1)) * 100}%` }} />
                    </span>
                    <span className="text-right font-data text-md">{(w * 100).toFixed(1)}%</span>
                  </li>
                );
              })}
            </ul>
          </Card>
        </div>
      ) : null}
    </div>
  );
}
