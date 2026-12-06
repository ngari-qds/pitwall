import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Card, NativeSelect, Skeleton, cn } from '@pitwall/ui';
import { Ban, CheckCircle2, CircleDashed, Rocket } from 'lucide-react';
import { api, errorMessage, type CoverageCell, type CoverageMap } from '../../ipc';
import { ordinalStep } from '../../lib/chartColors';
import { fmtInt } from '../../lib/format';
import { useRemembered } from '../../lib/useRemembered';
import { useScreenActive } from '../../lib/screenActive';

type Measure = 'simulated' | 'good' | 'live' | 'thisQuarter';

/** What the shade and the number in each cell show, with its three steps (a little, some, a lot). */
const MEASURES: Record<Measure, { label: string; unit: string; steps: [number, number, number]; hint: string }> = {
  simulated: { label: 'Simulations', unit: 'sims', steps: [1, 20, 100], hint: 'simulations in the window whose expression uses this data' },
  good: { label: 'Good results', unit: 'good', steps: [1, 3, 10], hint: 'results with Sharpe ≥ 1.25 and fitness ≥ 1' },
  live: { label: 'Live alphas', unit: 'live', steps: [1, 3, 10], hint: 'your submitted alphas still live' },
  thisQuarter: { label: "This quarter's alphas", unit: 'this Q', steps: [1, 2, 3], hint: 'submitted this quarter; 3 or more make the pyramid active' },
};

const valueOf = (c: CoverageCell, m: Measure) => c[m];
const levelOf = (v: number, [a, b, c]: [number, number, number]) => (v >= c ? 3 : v >= b ? 2 : v >= a ? 1 : 0);
const range = (from: number, to: number) => (to - 1 > from ? `${from}–${to - 1}` : `${from}`);

/** A pyramid's state in a word and an icon, never by colour alone. */
function StateMark({ state, offered, inverse }: { state: CoverageCell['state']; offered: boolean; inverse?: boolean }) {
  if (!offered) return <span className={cn('inline-flex items-center gap-0.5 text-[9px]', inverse ? 'text-white/90' : 'text-lo')}><Ban className="h-2.5 w-2.5" aria-hidden="true" />not offered</span>;
  if (state === 'active') return <span className={cn('inline-flex items-center gap-0.5 text-[9px] font-semibold', inverse ? 'text-white' : 'text-success-ink')}><CheckCircle2 className="h-2.5 w-2.5" aria-hidden="true" />active</span>;
  if (state === 'gap') return <span className={cn('inline-flex items-center gap-0.5 text-[9px] font-semibold', inverse ? 'text-white' : 'text-gold-ink')}><CircleDashed className="h-2.5 w-2.5" aria-hidden="true" />gap</span>;
  return null;
}

/**
 * The coverage map (L7): where your research has gone. Each pyramid (region · delay · data
 * category) shows the simulations of the last days that used its data, how many came out good
 * (Sharpe ≥ 1.25, fitness ≥ 1), the live alphas and this quarter's, and BRAIN's multiplier. Gaps
 * (open to you, little research, nothing this quarter) are marked; a click plans a mission there.
 */
export function CoveragePanel({ onPlan }: { onPlan: (intent: string) => void }) {
  const screenActive = useScreenActive();
  const [days, setDays] = useRemembered('missions.coverage.days', 90);
  const [map, setMap] = useState<CoverageMap | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [measure, setMeasure] = useRemembered<Measure>('missions.coverage.measure', 'simulated');
  useEffect(() => {
    if (!screenActive) return;
    let live = true;
    api
      .coverageMap(days)
      .then((m) => {
        if (!live) return;
        setMap(m);
        setError(null);
      })
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [days, screenActive]);

  const at = useMemo(() => {
    const m = new Map<string, CoverageCell>();
    for (const c of map?.cells ?? []) m.set(`${c.region}|${c.delay}|${c.category}`, c);
    return m;
  }, [map]);
  const gaps = useMemo(
    () => (map?.cells ?? []).filter((c) => c.state === 'gap').sort((a, b) => (b.multiplier ?? 1) - (a.multiplier ?? 1) || a.simulated - b.simulated),
    [map],
  );

  if (error) return <p className="text-sm text-danger-ink">{error}</p>;
  if (!map) return <Skeleton className="h-64" />;
  const cat = (c: string) => map.labels[c] ?? c;
  const cell = picked ? at.get(picked) : undefined;
  const m = MEASURES[MEASURES[measure] ? measure : 'simulated'];
  const tally = { active: 0, gap: 0, worked: 0, notOffered: 0 };
  for (const c of map.cells) {
    if (!c.offered) tally.notOffered += 1;
    else if (c.state === 'active') tally.active += 1;
    else if (c.state === 'gap') tally.gap += 1;
    else if (c.state === 'worked') tally.worked += 1;
  }

  return (
    <div className="grid h-full min-h-0 gap-3 xl:grid-cols-[minmax(0,1fr)_18rem]">
      <Card className="flex min-h-0 min-w-0 flex-col p-3">
        <div className="mb-2 grid shrink-0 gap-1.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-xs text-md">
              {map.quarter} · {fmtInt(map.simulations)} simulation(s) in the last {map.days} days, {fmtInt(map.placed)} placed by the data they use
            </p>
            <span className="flex items-center gap-2">
              <label className="flex items-center gap-1.5 text-[11px] text-lo">
                Show
                <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={measure} onChange={(e) => setMeasure(e.target.value as Measure)} aria-label="What the cells show">
                  {(Object.keys(MEASURES) as Measure[]).map((k) => (
                    <option key={k} value={k}>
                      {MEASURES[k].label}
                    </option>
                  ))}
                </NativeSelect>
              </label>
              <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={days} onChange={(e) => setDays(Number(e.target.value))} aria-label="Window">
                <option value={30}>30 days</option>
                <option value={90}>90 days</option>
                <option value={365}>a year</option>
              </NativeSelect>
            </span>
          </div>
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 border-y border-border py-1.5 text-[10px] text-lo" aria-label="Legend">
            <span className="flex items-center gap-1.5">
              <span className="font-semibold uppercase tracking-wider">Shade · {m.label.toLowerCase()}</span>
              <span className="flex items-center gap-1">
                <span className="inline-block h-3 w-4 border border-border bg-s1" aria-hidden="true" />0
              </span>
              {[1, 2, 3].map((k) => {
                const st = ordinalStep(k, 3);
                return (
                  <span key={k} className="flex items-center gap-1">
                    <span className="inline-block h-3 w-4 border border-border" style={{ background: st.fill ?? undefined }} aria-hidden="true" />
                    {k === 3 ? `${m.steps[2]}+` : range(m.steps[k - 1], m.steps[k])}
                  </span>
                );
              })}
            </span>
            <span className="flex items-center gap-1" title="Three or more of your alphas this quarter: Recommend and the autopilot leave it alone">
              <span className="inline-block h-3 w-4 border-2 border-success" aria-hidden="true" />
              <StateMark state="active" offered /> {tally.active} · 3+ alphas this quarter
            </span>
            <span className="flex items-center gap-1" title="Open to you, under 20 simulations in the window and nothing this quarter">
              <span className="inline-block h-3 w-4 border border-dashed border-gold" aria-hidden="true" />
              <StateMark state="gap" offered /> {tally.gap} · open, little research
            </span>
            <span className="flex items-center gap-1">
              <span className="inline-block h-3 w-4 border border-border bg-s2" aria-hidden="true" />
              <StateMark state="quiet" offered={false} /> {tally.notOffered}
            </span>
          </div>
        </div>
        {map.rows.length === 0 ? (
          <p className="text-sm text-md">No pyramids yet: fetch what this account may use and its catalog (Data screen), or BRAIN's pyramids (Portfolio → Refresh).</p>
        ) : (
          <div className="min-h-0 flex-1 overflow-auto">
            <table className="w-full table-fixed border-separate border-spacing-0.5 text-xs">
              <thead className="sticky top-0 bg-s1">
                <tr>
                  <th className="w-16 px-1 py-1" />
                  {map.categories.map((c) => (
                    <th key={c} className="truncate px-1 py-1 text-center font-body text-[10px] font-semibold uppercase tracking-wider text-lo" title={cat(c)}>
                      {cat(c)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {map.rows.map(([region, delay]) => (
                  <tr key={`${region}${delay}`}>
                    <th className="px-1 py-1 text-left font-data text-[11px] text-hi">
                      {region}·D{delay}
                    </th>
                    {map.categories.map((c) => {
                      const key = `${region}|${delay}|${c}`;
                      const x = at.get(key);
                      if (!x)
                        return (
                          <td key={c} className="h-11 bg-s2 text-center align-middle" title={`${region} · D${delay} · ${cat(c)}: not offered to you`}>
                            <StateMark state="quiet" offered={false} />
                          </td>
                        );
                      const v = valueOf(x, measure);
                      const st = ordinalStep(levelOf(v, m.steps), 3);
                      const inverse = st.ink === 'inv';
                      return (
                        <td key={c} className="p-0">
                          <button
                            type="button"
                            onClick={() => setPicked(key)}
                            aria-pressed={picked === key}
                            aria-label={`${region} D${delay} ${cat(c)}: ${v} ${m.label.toLowerCase()}${x.state === 'active' ? ', active' : x.state === 'gap' ? ', gap' : ''}${x.offered ? '' : ', not offered'}`}
                            title={`${region} · D${delay} · ${cat(c)}\n${x.simulated} simulation(s) · ${x.good} good · ${x.live} live · ${x.thisQuarter} this quarter${x.multiplier != null ? ` · multiplier ×${x.multiplier}` : ''}`}
                            className={cn(
                              'ah-focus-ring grid h-11 w-full place-items-center px-0.5 leading-tight',
                              x.state === 'active' ? 'border-2 border-success' : x.state === 'gap' ? 'border border-dashed border-gold' : 'border border-border',
                              picked === key && 'relative z-10 ring-2 ring-hi ring-offset-2 ring-offset-s1',
                              !x.offered && 'opacity-60',
                              !v && 'bg-s1',
                            )}
                            style={{ background: v ? (st.fill ?? undefined) : undefined }}
                          >
                            <span className={cn('font-data text-[11px]', inverse ? 'text-white' : v ? 'text-hi' : 'text-lo')}>
                              {v} <span className={cn('text-[9px]', inverse ? 'text-white/80' : 'text-lo')}>{m.unit}</span>
                            </span>
                            <StateMark state={x.state} offered={x.offered} inverse={inverse} />
                          </button>
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Card className="flex min-h-0 min-w-0 flex-col gap-3 p-3">
        {cell ? (
          <div className="grid shrink-0 gap-2">
            <p className="font-display text-lg font-bold uppercase leading-none text-hi">
              {cell.region} · D{cell.delay} · {cat(cell.category)}
            </p>
            <div className="flex flex-wrap gap-1">
              {cell.state === 'gap' ? <Badge variant="gold">gap</Badge> : null}
              {cell.state === 'active' ? <Badge variant="success">active this quarter</Badge> : null}
              {!cell.offered ? <Badge variant="neutral">not listed for you</Badge> : null}
              {cell.multiplier != null ? <Badge variant="accent">×{cell.multiplier}</Badge> : null}
            </div>
            <dl className="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
              <dt className="text-lo">Simulations</dt>
              <dd className="text-right font-data text-hi">{fmtInt(cell.simulated)}</dd>
              <dt className="text-lo">Good results</dt>
              <dd className="text-right font-data text-hi">{fmtInt(cell.good)}</dd>
              <dt className="text-lo">Live alphas</dt>
              <dd className="text-right font-data text-hi">{fmtInt(cell.live)}</dd>
              <dt className="text-lo">This quarter</dt>
              <dd className="text-right font-data text-hi">{fmtInt(cell.thisQuarter)}</dd>
            </dl>
            {cell.state === 'active' ? (
              <p className="text-[11px] text-lo">Active this quarter: Recommend and the autopilot leave it alone.</p>
            ) : (
              <Button variant="accent" onClick={() => onPlan(`${cell.region} D${cell.delay} ${cell.category}`)}>
                <Rocket className="h-4 w-4" aria-hidden="true" /> Plan a mission here
              </Button>
            )}
          </div>
        ) : (
          <p className="shrink-0 text-xs text-md">Pick a pyramid to see its figures and plan a mission there.</p>
        )}
        <div className="min-h-0 flex-1 overflow-y-auto">
          <p className="mb-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Gaps · {gaps.length}</p>
          {gaps.length ? (
            <button type="button" onClick={() => onPlan(`${gaps[0].region} D${gaps[0].delay} ${cat(gaps[0].category)}`)} className="ah-focus-ring mb-2 grid w-full gap-0.5 border border-gold/40 bg-gold/5 p-2 text-left">
              <span className="text-[11px] font-semibold text-gold-ink">Recommended: research {gaps[0].region}·D{gaps[0].delay}·{cat(gaps[0].category)}</span>
              <span className="text-[10px] text-md">
                Open to you{gaps[0].multiplier != null ? `, ×${gaps[0].multiplier} pyramid` : ''}, {gaps[0].simulated ? `only ${gaps[0].simulated} sim(s)` : 'no research'} and nothing this quarter — the highest-value gap. Start a mission here.
              </span>
            </button>
          ) : null}
          {gaps.length === 0 ? <p className="text-xs text-lo">No gap: every pyramid open to you has research or alphas this quarter.</p> : null}
          <ul className="grid gap-1">
            {gaps.slice(0, 40).map((g) => {
              const key = `${g.region}|${g.delay}|${g.category}`;
              return (
                <li key={key}>
                  <button type="button" onClick={() => setPicked(key)} className={cn('ah-focus-ring flex w-full items-center justify-between gap-2 border px-2 py-1 text-left text-xs', picked === key ? 'border-accent' : 'border-border hover:border-border-hi')}>
                    <span className="truncate text-hi">
                      {g.region} · D{g.delay} · {cat(g.category)}
                    </span>
                    <span className="shrink-0 font-data text-[11px] text-lo">{g.multiplier != null ? `×${g.multiplier}` : `${g.simulated} sims`}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      </Card>
    </div>
  );
}
