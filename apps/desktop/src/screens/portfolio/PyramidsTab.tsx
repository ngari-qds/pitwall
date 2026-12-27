import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Callout, Card, Skeleton, cn } from '@pitwall/ui';
import { api, errorMessage, type GeniusSnapshot, type PyramidCell, type StrategyOverview } from '../../ipc';
import { ordinalStep } from '../../lib/chartColors';
import { fmtAgo } from '../../lib/format';
import { useRemembered } from '../../lib/useRemembered';
import { useScreenActive } from '../../lib/screenActive';

/**
 * A per-alpha average, tidy to at most two decimals (46 ÷ 12 reads 3.83, not 3.8333333333333335),
 * with trailing zeros trimmed so a whole average stays whole (4, not 4.00). The exact sum ÷ count is
 * always in the figure's hint, so nothing is hidden — this is never rounded to a whole number the way
 * BRAIN's own Genius dashboard shows it (BRAIN's "4" is that rounding; this is the true average).
 */
const asIs = (x: number | null) => (x == null ? '—' : String(Math.round(x * 100) / 100));

type View = 'quarter' | 'live';

export type PyramidStatus = 'active' | 'oneAway' | 'started' | 'none';

/** A pyramid's state this quarter: active once it holds `threshold` alphas, one away just before. */
export function pyramidStatus(thisQuarter: number, threshold: number): PyramidStatus {
  if (thisQuarter >= threshold) return 'active';
  if (thisQuarter > 0 && thisQuarter === threshold - 1) return 'oneAway';
  if (thisQuarter > 0) return 'started';
  return 'none';
}

const STATUS_LABEL: Record<PyramidStatus, string> = { active: 'Active', oneAway: 'One away', started: 'Started', none: '' };

function Figure({ label, value, hint, tone = 'hi' }: { label: string; value: string; hint: string; tone?: 'hi' | 'accent' | 'success' }) {
  return (
    <div className="min-w-0 border border-border bg-s1 px-3 py-2" title={hint}>
      <p className="truncate font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</p>
      <p className={cn('break-all font-data leading-tight', value.length > 9 ? 'text-sm' : 'text-lg', tone === 'accent' ? 'text-accent-ink' : tone === 'success' ? 'text-success-ink' : 'text-hi')}>{value}</p>
      <p className="truncate text-[10px] text-lo">{hint}</p>
    </div>
  );
}

/**
 * Pyramids and Genius, first in Portfolio, from what was fetched from BRAIN only. The pyramids and
 * their counts this quarter are BRAIN's own (pyramid-alphas, with each pyramid's multiplier) once
 * fetched; until then they are counted from your fetched alphas and say so. The streak is BRAIN's
 * daily simulation record; operators per alpha are BRAIN's own count on each fetched alpha, fields
 * per alpha are read from the fetched code (data fields, not group fields); both shown as they
 * are, never rounded, with the sum and count they come from. A
 * figure not fetched shows a dash, never a guess. Recommend and the autopilot never aim at an
 * Active pyramid this quarter.
 */
export function PyramidsTab({ version = 0 }: { version?: number }) {
  const [o, setO] = useState<StrategyOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [operatorsError, setOperatorsError] = useState<string | null>(null);
  const [refreshingOperators, setRefreshingOperators] = useState(false);
  const [view, setView] = useRemembered<View>('portfolio.pyramids.view', 'quarter');
  const screenActive = useScreenActive();
  useEffect(() => {
    if (!screenActive) return;
    api
      .strategyOverview()
      .then((x) => {
        setO(x);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, [version, screenActive]);

  async function refreshOperators() {
    setRefreshingOperators(true);
    setOperatorsError(null);
    try {
      await api.refreshQuarterOperators();
      setO(await api.strategyOverview());
    } catch (e) {
      setOperatorsError(errorMessage(e));
    } finally {
      setRefreshingOperators(false);
    }
  }

  const counts = useMemo(() => {
    const out = { active: [] as PyramidCell[], oneAway: [] as PyramidCell[], started: [] as PyramidCell[] };
    for (const c of o?.grid.cells ?? []) {
      const s = pyramidStatus(c.thisQuarter, o?.threshold ?? 3);
      if (s !== 'none') out[s].push(c);
    }
    return out;
  }, [o]);

  if (error) return <Callout tone="gold">{error}</Callout>;
  if (!o) return <Skeleton className="h-96" />;
  const g = o.genius;
  const brain = o.grid.source === 'brain';
  const cat = (c: string) => o.grid.labels[c] ?? c;
  const at = (region: string, delay: number, category: string): PyramidCell | undefined => o.grid.cells.find((c) => c.region === region && c.delay === delay && c.category === category);
  const name = (c: { region: string; delay: number; category: string }) => `${c.region}·D${c.delay} ${cat(c.category)}`;
  const streak = g.streak == null ? '—' : `${g.streakAtLeast ? '≥ ' : ''}${g.streak} d`;
  const streakHint = g.streak == null ? 'not fetched: Refresh' : [g.longestStreak != null ? `longest ${g.longestStreak} d` : null, g.simulationsToday != null ? `${g.simulationsToday} today` : null].filter(Boolean).join(' · ') || "BRAIN's daily record";
  const missingOps = g.regularSubmissions - g.operatorsOver;
  const opsHint = !g.operatorsOver ? 'No operator counts available for this quarter'
    : `${g.operatorsSum} ÷ ${g.operatorsOver} · ${g.operatorsFromBrain} BRAIN · ${g.operatorsOver - g.operatorsFromBrain} from code${missingOps > 0 ? ` · ${missingOps} missing` : ''}`;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" loading={refreshingOperators} disabled={refreshingOperators} onClick={refreshOperators}>Refresh quarter operators</Button>
        {operatorsError ? <span className="text-xs text-danger-ink" role="alert">{operatorsError}</span> : null}
      </div>
      <div className="grid shrink-0 grid-cols-2 gap-2 sm:grid-cols-4 xl:grid-cols-7">
        <Figure label={`Active · ${g.quarter}`} value={String(counts.active.length)} hint={`${o.threshold}+ alphas this quarter`} tone={counts.active.length ? 'success' : 'hi'} />
        <Figure label="One away" value={String(counts.oneAway.length)} hint="one alpha short" tone={counts.oneAway.length ? 'accent' : 'hi'} />
        <Figure label="Started" value={String(counts.started.length)} hint="fewer alphas so far" />
        <Figure label="Signals" value={String(g.signals)} hint={g.signalsFromBrain ? "BRAIN's submissions this quarter" : 'fetched alphas submitted this quarter'} />
        <Figure label="Ops / alpha" value={asIs(g.avgOperators)} hint={opsHint} />
        <Figure label="Fields / alpha" value={asIs(g.avgFields)} hint={g.counted ? `${g.fieldsSum} ÷ ${g.counted} from the fetched code · ${g.totalFields} distinct` : 'no submitted regular alpha fetched'} />
        <Figure label="Streak" value={streak} hint={streakHint} tone={(g.streak ?? 0) >= 7 ? 'accent' : 'hi'} />
      </div>
      <p className="-mt-1 shrink-0 truncate text-[11px] text-lo" title={brain ? undefined : 'Refresh (top right) fetches BRAIN\'s own pyramid counts, multipliers and simulation streak'}>
        {brain ? `Pyramids, counts and multipliers are BRAIN's own for ${o.grid.quarter}` : 'Counts this quarter come from your fetched alphas; BRAIN\'s own counts are not fetched yet (Refresh, top right)'}
        {o.grid.fetchedAt ? ` · fetched ${fmtAgo(o.grid.fetchedAt)}` : ''}
        {g.geniusLevel ? ` · Genius level ${g.geniusLevel}` : ''}
      </p>

      <div className="grid min-h-0 flex-1 gap-3 xl:grid-cols-[minmax(0,1fr)_17rem]">
        <Card className="flex min-h-0 min-w-0 flex-col p-3">
          <div className="mb-2 flex shrink-0 flex-wrap items-center justify-between gap-2">
            <div className="flex border border-border" role="radiogroup" aria-label="What the grid shows">
              {(
                [
                  ['quarter', 'This quarter'],
                  ['live', 'Live alphas'],
                ] as const
              ).map(([v, label]) => (
                <button
                  key={v}
                  type="button"
                  role="radio"
                  aria-checked={view === v}
                  onClick={() => setView(v)}
                  className={cn('ah-focus-ring px-3 py-1 font-body text-[11px] font-semibold uppercase tracking-widest', view === v ? 'bg-accent/10 text-accent-ink' : 'text-md hover:text-hi')}
                >
                  {label}
                </button>
              ))}
            </div>
            <Legend view={view} threshold={o.threshold} />
          </div>
          {o.grid.rows.length === 0 ? (
            <p className="text-sm text-md">No pyramids yet: Refresh (top right) fetches them from BRAIN.</p>
          ) : (
            <div className="min-h-0 flex-1 overflow-auto">
              <table className="w-full table-fixed border-separate border-spacing-0.5 text-xs">
                <thead className="sticky top-0 bg-s1">
                  <tr>
                    <th className="w-16 px-1 py-1 text-left font-body text-[10px] font-semibold uppercase tracking-widest text-lo" />
                    {o.grid.categories.map((c) => (
                      <th key={c} className="truncate px-1 py-1 text-center font-body text-[10px] font-semibold uppercase tracking-wider text-lo" title={cat(c)}>
                        {cat(c)}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {o.grid.rows.map(([region, delay]) => (
                    <tr key={`${region}${delay}`}>
                      <th className="px-1 py-1 text-left font-data text-[11px] text-hi">
                        {region}·D{delay}
                      </th>
                      {o.grid.categories.map((c) => (
                        <Cell key={c} cell={at(region, delay, c)} view={view} threshold={o.threshold} label={`${region} · D${delay} · ${cat(c)}`} />
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>

        <Card className="flex min-h-0 min-w-0 flex-col p-3">
          <p className="mb-2 shrink-0 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Where to aim next</p>
          <div className="min-h-0 flex-1 overflow-y-auto">
            <Group title="One away" tone="accent" items={counts.oneAway.map((c) => [name(c), `${c.thisQuarter}/${o.threshold}`])} empty="None one alpha short this quarter." />
            <Group title="Started" items={counts.started.map((c) => [name(c), `${c.thisQuarter}/${o.threshold}`])} empty="None started and short." />
            <Group title={`Untouched · ${o.gaps.length}`} items={o.gaps.map((c) => [name(c), c.multiplier != null ? `×${c.multiplier}` : ''])} empty="Every pyramid you may use has an alpha of yours." />
            <Group title="Active (left alone)" tone="success" items={counts.active.map((c) => [name(c), `${c.thisQuarter}`])} empty="None active yet this quarter." />
            <GeniusHistory version={version} />
          </div>
          <p className="mt-2 shrink-0 text-[11px] leading-snug text-lo">Recommend and the autopilot aim at one-away and untouched pyramids, and never at an active one this quarter. BRAIN's own figures decide.</p>
        </Card>
      </div>
    </div>
  );
}

function Legend({ view, threshold }: { view: View; threshold: number }) {
  const steps = view === 'quarter' ? [1, threshold - 1, threshold].filter((k, i, a) => k > 0 && a.indexOf(k) === i) : [1, 2, 3];
  return (
    <span className="flex flex-wrap items-center gap-2 text-[10px] text-lo" aria-label="Legend">
      {steps.map((k) => {
        const s = ordinalStep(k, view === 'quarter' ? threshold : 3);
        const status = pyramidStatus(k, threshold);
        return (
          <span key={k} className="flex items-center gap-1">
            <span className={cn('inline-block h-3 w-4 border', s.fill ? 'border-transparent' : 'border-border')} style={s.fill ? { background: s.fill } : undefined} />
            {view === 'quarter' ? STATUS_LABEL[status] : k === 3 ? '3+ live' : `${k} live`}
          </span>
        );
      })}
      <span className="flex items-center gap-1">
        <span className="inline-block h-3 w-4 border border-dashed border-border" /> not offered
      </span>
    </span>
  );
}

function Cell({ cell, view, threshold, label }: { cell: PyramidCell | undefined; view: View; threshold: number; label: string }) {
  const q = cell?.thisQuarter ?? 0;
  const live = cell?.live ?? 0;
  const offered = cell?.offered ?? false;
  const value = view === 'quarter' ? q : live;
  const s = ordinalStep(value, view === 'quarter' ? threshold : 3);
  const status = pyramidStatus(q, threshold);
  const inv = s.ink === 'inv';
  return (
    <td
      title={`${label}: ${q} submitted this quarter${status !== 'none' ? ` (${STATUS_LABEL[status].toLowerCase()})` : ''}, ${live} live${cell?.multiplier != null ? ` · multiplier ×${cell.multiplier}` : ''}${offered ? '' : ' · not listed by BRAIN or the fetched catalog'}`}
      className={cn('h-9 px-1 text-center align-middle', !s.fill && (offered ? 'border border-border' : 'border border-dashed border-border'))}
      style={s.fill ? { background: s.fill } : undefined}
    >
      {value ? (
        <span className={cn('grid leading-tight', inv ? 'text-inv' : 'text-hi')}>
          <span className="font-data text-xs">{view === 'quarter' ? `${q}/${threshold}` : live}</span>
          {view === 'quarter' && status !== 'none' ? <span className={cn('truncate text-[9px] font-semibold uppercase tracking-wider', inv ? 'text-inv/85' : 'text-lo')}>{STATUS_LABEL[status]}</span> : null}
          {view === 'live' ? <span className={cn('text-[9px]', inv ? 'text-inv/80' : 'text-lo')}>{q} this qtr</span> : null}
        </span>
      ) : cell?.multiplier != null ? (
        <span className="font-data text-[10px] text-lo">×{cell.multiplier}</span>
      ) : null}
    </td>
  );
}

function Group({ title, items, empty, tone }: { title: string; items: [string, string][]; empty: string; tone?: 'accent' | 'success' }) {
  return (
    <section className="mb-3">
      <p className="mb-1 flex items-center gap-2 font-body text-[10px] font-semibold uppercase tracking-widest text-md">
        {title}
        {items.length && tone ? <Badge variant={tone}>{items.length}</Badge> : null}
      </p>
      {items.length ? (
        <ul className="flex flex-wrap gap-1">
          {items.map(([n, v]) => (
            <li key={n} className="border border-border px-1.5 py-0.5 font-data text-[11px] text-md">
              {n}
              {v ? <span className="ml-1 text-lo">{v}</span> : null}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-[11px] text-lo">{empty}</p>
      )}
    </section>
  );
}

/** Genius figures kept once a day (when this tab is opened), newest first, with what moved. */
function GeniusHistory({ version }: { version: number }) {
  const [rows, setRows] = useState<GeniusSnapshot[] | null>(null);
  useEffect(() => {
    api.geniusHistory(14).then(setRows).catch(() => setRows([]));
  }, [version]);
  if (!rows?.length) return null;
  const n = (s: GeniusSnapshot, k: string) => (typeof s.stats[k] === 'number' ? (s.stats[k] as number) : null);
  const delta = (s: GeniusSnapshot, k: string) => {
    const d = s.change[k];
    return d ? <span className={d > 0 ? 'text-success-ink' : 'text-danger-ink'}> {d > 0 ? '+' : ''}{Number.isInteger(d) ? d : d.toFixed(2)}</span> : null;
  };
  return (
    <div className="mt-3">
      <p className="mb-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Genius over time</p>
      <table className="w-full text-[11px]">
        <thead className="text-left text-lo">
          <tr><th className="font-normal">Day</th><th className="text-right font-normal">Signals</th><th className="text-right font-normal">Ops</th><th className="text-right font-normal">Streak</th></tr>
        </thead>
        <tbody>
          {rows.slice(0, 7).map((s) => (
            <tr key={s.day} className="border-t border-border">
              <td className="font-data text-hi">{s.day.slice(5)}</td>
              <td className="text-right font-data">{n(s, 'signals') ?? '—'}{delta(s, 'signals')}</td>
              <td className="text-right font-data" title="Distinct operators across this quarter's submitted alphas">{n(s, 'totalOperators') ?? '—'}{delta(s, 'totalOperators')}</td>
              <td className="text-right font-data">{n(s, 'streak') ?? '—'}{delta(s, 'streak')}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
