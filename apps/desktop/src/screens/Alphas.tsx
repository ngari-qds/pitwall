import { UnsubmittedScreen } from './alphas/UnsubmittedScreen';
import { RepairChecks } from './alphas/RepairChecks';
import { RepairInbox } from './alphas/RepairInbox';
import { invoke } from '@tauri-apps/api/core';
import { useDestination } from '../lib/useDestination';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import toast from '../lib/toast';
import { Badge, Button, Card, EmptyState, ErrorState, Field, Input, NativeSelect, PageHeader, Panel, Skeleton, Tabs, cn } from '@pitwall/ui';
import { Bookmark, DatabaseZap, Download, GitCompare, GitCompareArrows, Layers, LineChart, PenLine, RefreshCw, Send, Tags, Trash2, TrendingDown, Waves, X, Copy } from 'lucide-react';
import { SubmitReview } from './race/SubmitReview';
import { Writeup } from './alphas/Writeup';
import { AlphaActions, copyText } from '../components/AlphaActions';
import { RobustnessPanel } from './race/RobustnessPanel';
import { api, errorMessage, inTauri, type AlphaFilter, type AlphaSet, type AlphaOrder, type AlphaRow, type CorrelationScope, type Correlated, type FamilyIntegrity, type HomeSummary, type Series, type TagCount } from '../ipc';
import { Checks, COLORS, IsSummary, OsRerun, Properties, Swatch, YearlyStats } from './alphas/AlphaFacts';
import { ExperimentDrawer } from '../components/ExperimentHistory';
import { Compare } from './alphas/Compare';
import { BulkEdit } from './alphas/BulkEdit';
import { Shortlists } from './alphas/Shortlists';
import { Drawer } from '../components/Drawer';
import { useRemembered } from '../lib/useRemembered';
import { openWorkspace, take } from '../lib/intent';
import { PnlChart } from '../components/PnlChart';
import { Explain } from '../components/Explain';
import { fmtAgo, fmtInt } from '../lib/format';
import { HIGH_TURNOVER, sendToDecorrelate, sendToWorkbench } from '../lib/workbenchDraft';
import { ScreenGuide } from '../components/ScreenGuide';
import { useScreenActive } from '../lib/screenActive';

const isSuper = (a: AlphaRow | undefined) => a?.kind === 'SUPER';

/** What an alpha is, as text: its code, or a SuperAlpha's two parts. */
function codeText(a: AlphaRow): string {
  return isSuper(a) ? `selection: ${a.selection ?? '—'} · combo: ${a.combo ?? '—'}` : (a.code ?? '');
}

const fmt = (v: number | null | undefined, digits = 2) => (v == null ? '—' : v.toFixed(digits));
const statusVariant = (s: string | null) => (s === 'ACTIVE' ? 'success' : s === 'UNSUBMITTED' ? 'neutral' : s === 'DECOMMISSIONED' ? 'danger' : 'gold') as 'success' | 'neutral' | 'danger' | 'gold';

function verdict(p: number): { text: string; tone: string } {
  if (p >= 0.95) return { text: 'Likely skill', tone: 'text-success-ink' };
  if (p >= 0.5) return { text: 'More likely skill than luck · not conclusive', tone: 'text-gold-ink' };
  return { text: 'Indistinguishable from the best of many tries', tone: 'text-danger-ink' };
}

const SCOPES: { value: CorrelationScope; label: string }[] = [
  { value: 'sameRegion', label: 'Same region' },
  { value: 'submitted', label: 'Submitted only' },
  { value: 'all', label: 'All alphas' },
];

function Stat({ label, value, note, tone = 'text-hi' }: { label: string; value: string; note: string; tone?: string }) {
  return (
    <div>
      <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{label}</p>
      <p className={cn('mt-1 font-data text-2xl', tone)}>{value}</p>
      <p className={cn('mt-1 text-xs', tone === 'text-hi' ? 'text-lo' : tone)}>{note}</p>
    </div>
  );
}

/** One alpha: its daily PnL, how much of its Sharpe survives the search, and its nearest neighbours. */
function AlphaDetail({ alphaId, row, refresh, onClose, onSelect, onPnlSynced, onOpenWorkbench, onChanged }: { alphaId: string; row: AlphaRow | undefined; refresh: number; onClose: () => void; onSelect: (id: string) => void; onPnlSynced: () => void; onOpenWorkbench?: () => void; onChanged: () => void }) {
  const [historyOpen, setHistoryOpen] = useState(false);
  const [tab, setTab] = useState<'pnl' | 'risk' | 'research' | 'manage'>('pnl');
  const [version, setVersion] = useState(0);
  const [pnl, setPnl] = useState<Series | null | undefined>(undefined);
  const [shown, setShown] = useState<Series | null>(null);
  const [integrity, setIntegrity] = useState<FamilyIntegrity | null | undefined>(undefined);
  const [reviewing, setReviewing] = useState(false);
  const [repairOpen, setRepairOpen] = useState(false);
  const [scope, setScope] = useState<CorrelationScope>('sameRegion');
  const [corr, setCorr] = useState<Correlated[] | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [fetching, setFetching] = useState(false);
  useEffect(() => {
    let live = true;
    setPnl(undefined);
    setIntegrity(undefined);
    setError(null);
    api.alphaPnl(alphaId).then((s) => {
      if (!live) return;
      setPnl(s);
      setShown(s);
    }).catch((e) => live && setError(errorMessage(e)));
    api.alphaIntegrity(alphaId).then((d) => live && setIntegrity(d)).catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [alphaId, version, refresh]);

  useEffect(() => {
    let live = true;
    setCorr(undefined);
    api.alphaCorrelations(alphaId, scope, 10).then((c) => live && setCorr(c)).catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [alphaId, scope, version, refresh]);

  async function fetchPnl() {
    setFetching(true);
    try {
      const r = await api.syncPnl(null, [alphaId]);
      if (r.stored) toast.success(`Stored ${alphaId}'s daily PnL`);
      else if (r.rateLimited) toast.error('BRAIN is rate-limiting requests. Try again in a minute.');
      else if (r.notReady) toast('BRAIN is still computing this PnL. Try again shortly.');
      else toast.error('BRAIN has no daily PnL for this alpha.');
      onPnlSynced();
      setVersion((v) => v + 1);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setFetching(false);
    }
  }

  const exact = integrity?.method === 'dailyPnl';
  return (
    <Card className="grid gap-3 p-3">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0">
          <span className="mb-4 block h-px w-10 bg-accent" aria-hidden="true" />
          <h3 className="flex items-center gap-2 font-display text-2xl font-bold uppercase leading-none text-hi">
            <Swatch color={row?.color} />
            {isSuper(row) ? 'SuperAlpha' : 'Alpha'} · <span className="font-data text-xl">{alphaId}</span>
            {row?.name ? <span className="truncate font-body text-sm font-normal normal-case text-md">{row.name}</span> : null}
          </h3>
          <AlphaActions
            className="mt-1"
            alphaId={alphaId}
            expression={row ? (isSuper(row) ? `${row.selection ?? ''}\n${row.combo ?? ''}` : row.code) : null}
            open={false}
            submit={false}
          />
          {row ? (
            <div className="mt-2 grid min-w-0 gap-1 text-xs text-md">
              <p className="flex flex-wrap items-center gap-x-3 gap-y-1">
                <span className="font-data text-lo">{[row.region, row.delay, row.universe].filter((x) => x != null).join('·')}</span>
                {isSuper(row) ? <Badge variant="gold">SuperAlpha</Badge> : null}
                <Badge variant={statusVariant(row.status)}>{row.status ?? '?'}</Badge>
                {!isSuper(row) && row.operatorCount != null ? <span className="font-data text-lo" title="BRAIN's own operator count for this alpha, as received">{row.operatorCount} operators (BRAIN)</span> : null}
              </p>
              {isSuper(row) ? (
                <>
                  <p className="break-words font-data"><span className="text-lo">selection </span>{row.selection ?? '—'}</p>
                  <p className="break-words font-data"><span className="text-lo">combo </span>{row.combo ?? '—'}</p>
                </>
              ) : (
                <p className="break-words font-data">{row.code}</p>
              )}
            </div>
          ) : null}
        </div>
        <div className="flex flex-wrap items-center justify-end gap-2">
          {row && onOpenWorkbench && (row.code || (row.selection && row.combo)) ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                // It opens where it lives: its own region, delay, universe and neutralization.
                const settings = { region: row.region ?? undefined, delay: row.delay ?? undefined, universe: row.universe ?? undefined, neutralization: row.neutralization ?? undefined };
                sendToWorkbench(isSuper(row) ? { selection: row.selection ?? '', combo: row.combo ?? '', settings } : { expression: row.code ?? '', settings });
                onOpenWorkbench();
              }}
              title={isSuper(row) ? "Open this SuperAlpha's selection and combo in the Workbench" : 'Open this code in the Workbench'}
            >
              <PenLine className="h-4 w-4" aria-hidden="true" /> Workbench
            </Button>
          ) : null}
          {row && onOpenWorkbench && row.code && !isSuper(row) ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                sendToDecorrelate(row.alphaId);
                onOpenWorkbench();
              }}
              title="Variants of this alpha with its signal distributed differently, to lower its correlation"
            >
              <GitCompareArrows className="h-4 w-4" aria-hidden="true" /> Decorrelate
            </Button>
          ) : null}
          {row && onOpenWorkbench && row.code && !isSuper(row) && (row.is?.turnover ?? 0) >= HIGH_TURNOVER ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                sendToDecorrelate(row.alphaId, 'turnover');
                onOpenWorkbench();
              }}
              title={`Turnover ${Math.round((row.is?.turnover ?? 0) * 100)}%: rerun it wrapped by the operators that make it trade less, and with a longer decay`}
            >
              <Waves className="h-4 w-4" aria-hidden="true" /> Cut turnover
            </Button>
          ) : null}
          {row && onOpenWorkbench && row.code && !isSuper(row) && row.is?.returns != null && row.is?.drawdown != null && Math.abs(row.is.drawdown) >= row.is.returns ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                sendToDecorrelate(row.alphaId, 'drawdown');
                onOpenWorkbench();
              }}
              title="The drawdown is not below the returns: rerun it clipped, bounded or smoothed, with a lower truncation or a finer neutralization"
            >
              <TrendingDown className="h-4 w-4" aria-hidden="true" /> Cut drawdown
            </Button>
          ) : null}
          {row && row.status !== 'ACTIVE' ? (
            <Button size="sm" variant="outline" onClick={() => setReviewing((v) => !v)}>
              <Send className="h-4 w-4" aria-hidden="true" /> {reviewing ? 'Hide review' : 'Review & submit'}
            </Button>
          ) : null}
          {row ? <Button size="sm" variant="outline" onClick={() => setRepairOpen(true)}>Repair checks</Button> : null}
          <Button variant="ghost" size="icon" onClick={onClose} aria-label="Close">
            <X className="h-4 w-4" aria-hidden="true" />
          </Button>
        </div>
      </div>
      {row ? (
        <div className="mt-4">
          <IsSummary row={row} />
        </div>
      ) : null}
      {repairOpen ? <RepairChecks alphaId={alphaId} close={() => setRepairOpen(false)}
        onWorkbench={onOpenWorkbench ? (expression, settings) => { sendToWorkbench({ expression, settings }); setRepairOpen(false); onOpenWorkbench(); } : undefined}
        onFields={onOpenWorkbench ? () => { sendToDecorrelate(alphaId); setRepairOpen(false); onOpenWorkbench(); } : undefined} /> : null}
      {error ? <p className="mt-4 text-sm text-danger-ink" role="alert">{error}</p> : null}
      {reviewing ? (
        <div className="mt-6">
          <SubmitReview alphaId={alphaId} onClose={() => setReviewing(false)} />
        </div>
      ) : null}

      <Tabs label="Alpha detail" value={tab} onChange={setTab} tabs={[
        { value: 'pnl', label: 'Performance' }, { value: 'risk', label: 'Integrity & correlations' },
        { value: 'research', label: 'Research' }, { value: 'manage', label: 'Checks & properties' },
      ]} />
      {tab === 'pnl' ? <Card flat className="min-w-0 p-3">
          {pnl === undefined && shown ? <PnlChart series={shown} dimmed /> : null}
          {pnl === undefined && !shown ? <Skeleton className="h-[300px]" /> : null}
          {pnl ? <PnlChart series={pnl} /> : null}
          {pnl === null ? (
            <div className="flex flex-wrap items-center justify-between gap-4 border border-dashed border-border-hi bg-s2 px-5 py-4">
              <div>
                <p className="font-body text-sm font-semibold text-hi">No daily PnL for this alpha yet</p>
                <p className="mt-1 text-xs text-md">One or two API calls, never a simulation. It makes the integrity figures below exact and enables the correlation list.</p>
              </div>
              <Button variant="accent" onClick={fetchPnl} loading={fetching}>
                {!fetching ? <LineChart className="h-4 w-4" aria-hidden="true" /> : null} Fetch daily PnL
              </Button>
            </div>
          ) : null}

      </Card> : null}
      {tab === 'risk' ? <div className="grid min-w-0 items-start gap-3 lg:grid-cols-2">
          <Card flat className="min-w-0 p-3"><section aria-label="Integrity" aria-live="polite">
            <div className="flex flex-wrap items-center gap-3">
              <h4 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Integrity · how much Sharpe survives the search</h4>
              {integrity ? <Badge variant={exact ? 'success' : 'gold'}>{exact ? 'From daily PnL' : 'Approximate · PnL not synced'}</Badge> : null}
            </div>
            {integrity === undefined && !error ? <Skeleton className="mt-4 h-28" /> : null}
            {integrity === null ? <p className="mt-3 text-sm text-md">This alpha has no in-sample Sharpe or its code did not parse, so it has no family to judge against.</p> : null}
            {integrity ? (
              <>
                <div className="mt-4 grid grid-cols-2 gap-6 md:grid-cols-4">
                  <Stat label="Sharpe (IS)" value={integrity.sharpe.toFixed(2)} note={`#${integrity.rank} of ${fmtInt(integrity.familySize)} in its family`} />
                  <Stat label="Luck benchmark" value={integrity.luckBenchmark.toFixed(2)} note={`expected best of ${exact ? integrity.effectiveTrials.toFixed(1) : fmtInt(integrity.familySize)} ${exact ? 'effective' : 'unskilled'} tries`} />
                  <Stat label="Deflated Sharpe" value={integrity.deflated.toFixed(3)} note={verdict(integrity.deflated).text} tone={verdict(integrity.deflated).tone} />
                  <Stat label="PSR vs zero" value={integrity.psrZero.toFixed(3)} note="ignores the search; what most tools show" />
                </div>
                <ul className="mt-5 grid gap-1 border-t border-border pt-4">
                  {integrity.assumptions.map((a) => (
                    <li key={a} className="text-xs leading-relaxed text-md">· {a}</li>
                  ))}
                </ul>
              </>
            ) : null}
          </section></Card>
          <Card flat className="min-w-0 p-3">
        <section aria-label="Most correlated alphas" className="content-start">
          <div className="flex items-end justify-between gap-3">
            <div>
              <h4 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Most correlated</h4>
              <p className="mt-1 text-xs text-md">Daily PnL, last 4 years</p>
            </div>
            <NativeSelect aria-label="Compare with" value={scope} onChange={(e) => setScope(e.target.value as CorrelationScope)} className="w-40">
              {SCOPES.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
            </NativeSelect>
          </div>
          {corr === undefined ? <Skeleton className="mt-3 h-48" /> : null}
          {corr === null ? <p className="mt-4 text-sm text-md">Fetch this alpha&apos;s daily PnL to compare it with your others.</p> : null}
          {corr && corr.length === 0 ? <p className="mt-4 text-sm text-md">No other alpha in this scope has daily PnL yet. Use Sync PnL above.</p> : null}
          {corr && corr.length ? (
            <ol className="mt-3 border border-border">
              <li className="grid grid-cols-[minmax(0,1fr)_56px_56px] gap-2 border-b border-border bg-s2 px-3 py-1.5 font-body text-[11px] font-semibold uppercase tracking-widest text-lo" aria-hidden="true">
                <span>Alpha</span>
                <span className="text-right">Sharpe</span>
                <span className="text-right normal-case">ρ</span>
              </li>
              {corr.map((c) => {
                const high = Math.abs(c.rho) >= 0.7;
                return (
                  <li key={c.alphaId} className="border-b border-border last:border-0">
                    <button
                      type="button"
                      onClick={() => onSelect(c.alphaId)}
                      className="ah-focus-ring grid w-full grid-cols-[minmax(0,1fr)_56px_56px] items-center gap-2 px-3 py-2 text-left hover:bg-s2"
                      aria-label={`${c.alphaId}: correlation ${c.rho.toFixed(2)} over ${c.observations} days${high ? ', above 0.7' : ''}. Open it.`}
                    >
                      <span className="flex min-w-0 items-center gap-2">
                        <span className="truncate font-data text-xs text-hi">{c.alphaId}</span>
                        {c.status === 'ACTIVE' ? <Badge variant="success">Active</Badge> : null}
                      </span>
                      <span className="text-right font-data text-xs tabular-nums text-md">{fmt(c.sharpe)}</span>
                      <span className={cn('text-right font-data text-sm tabular-nums', high ? 'font-semibold text-danger-ink' : 'text-hi')}>
                        {c.rho >= 0 ? '' : '−'}{Math.abs(c.rho).toFixed(2)}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ol>
          ) : null}
          <p className="mt-3 text-xs leading-relaxed text-lo">
            BRAIN refuses a submission whose PnL correlates above 0.7 with one of your submitted alphas; ρ at or above 0.7 is marked. Computed locally, so it costs nothing.
          </p>
        </section>
          </Card>
        </div> : null}
        {tab === 'research' ? <div className="grid min-w-0 items-start gap-2 md:grid-cols-2">
          <Card flat className="p-3"><Button size="sm" variant="outline" onClick={() => openWorkspace('compare', alphaId)}>Evidence &amp; Robustness</Button></Card>
          {!reviewing ? (
            <Panel id="alphas.yearly" flat title="By year (BRAIN)" summary="BRAIN's own Sharpe, fitness, turnover, returns and drawdown for each year" defaultOpen={false}>
              <YearlyStats alphaId={alphaId} />
            </Panel>
          ) : null}
          {row && !isSuper(row) && !reviewing ? (
            <Panel id="alphas.explain" flat title="Explain this result" summary="Each failing check in words with what usually fixes it; with AI, the Analyst's diagnosis and checked rewrites" defaultOpen={false}>
              <Explain alphaId={alphaId} />
            </Panel>
          ) : null}
          {row && !isSuper(row) && !reviewing ? (
            <Panel id="alphas.writeup" flat title="Rewrite & describe" summary="Named steps under a HYPOTHESIS / IMPLEMENTATION comment, the Idea and rationales, re-simulated as the same alpha and written on BRAIN for you to submit" defaultOpen={false}>
              <Writeup alphaId={alphaId} onOpen={onSelect} />
            </Panel>
          ) : null}
          {row && !isSuper(row) && !reviewing ? (
            <Panel id="alphas.robustness" flat title="Robustness" summary="Plateau, ablation, ladders, rank test, transfer: what each costs before it runs" defaultOpen={false}>
              <RobustnessPanel alphaId={alphaId} />
            </Panel>
          ) : null}
          {row && isSuper(row) && !reviewing ? (
            <Panel id="alphas.osrerun" flat title="Out-of-sample re-run" summary="Does the gain hold with every component counted only after it was submitted?" defaultOpen={false}>
              <OsRerun alphaId={alphaId} />
            </Panel>
          ) : null}
          <Card flat className="p-2"><Button size="sm" variant="outline" onClick={() => setHistoryOpen(true)}>Experiment record</Button></Card>
        </div> : null}
        {historyOpen ? <ExperimentDrawer reference={alphaId} onClose={() => setHistoryOpen(false)} /> : null}
        {tab === 'manage' ? <div className="grid min-w-0 items-start gap-3 lg:grid-cols-2">
          <Card flat className="min-w-0 p-3"><Checks alphaId={alphaId} /></Card>
          {row ? <Card flat className="min-w-0 p-3"><Properties row={row} onChanged={onChanged} /></Card> : null}
        </div> : null}
    </Card>
  );
}

/** Rows fetched at a time, the most kept for one list, and the table's fixed row height. */
const PAGE = 2_000;
const MAX_ROWS = 50_000;
const ROW_H = 43;
/** Rows drawn beyond the visible ones, above and below. */
const OVERSCAN = 12;

/** A saved set of filters, remembered on this computer. */
interface SavedView {
  name: string;
  filter: AlphaFilter;
  minSharpe: string;
  code: string;
}

/** The local warehouse: every alpha you own, filtered without touching BRAIN. */
export function Alphas({ accountId, syncedUntil, pnl, onSynced, onOpenWorkbench }: { accountId: string; syncedUntil: string | null | undefined; pnl: HomeSummary['pnl'] | undefined; onSynced: () => void; onOpenWorkbench?: () => void }) {
  const [destination, setDestination] = useDestination('alphas');
  const [repairAlpha, setRepairAlpha] = useState<string | null>(null);
  useEffect(() => { if (destination?.alphaId) setRepairAlpha(destination.alphaId); }, [destination]);
  const [filter, setFilter] = useRemembered<AlphaFilter>('alphas.filter', { order: 'newest', limit: 500 });
  const [views, setViews] = useRemembered<SavedView[]>('alphas.views', []);
  const [viewName, setViewName] = useState('');
  const [naming, setNaming] = useState(false);
  const [tags, setTags] = useState<TagCount[]>([]);
  const [checked, setChecked] = useState<string[]>([]);
  const [shortlists, setShortlists] = useState(false);
  const [advanced, setAdvanced] = useState(false);
  const [shortlistIds, setShortlistIds] = useState<string[] | null>(null);
  const [panel, setPanel] = useState<null | 'compare' | 'edit'>(null);
  const [exporting, setExporting] = useState(false);
  // Regions this account may use (from its synced access), plus any your alphas already have.
  const [regions, setRegions] = useState<string[]>([]);
  useEffect(() => {
    api
      .dataOverview()
      .then((d) => setRegions([...new Set(d.access.map((a) => a.region))]))
      .catch(() => undefined);
  }, []);
  const [minSharpe, setMinSharpe] = useRemembered('alphas.minSharpe', '');
  const [code, setCode] = useRemembered('alphas.code', '');
  const [rows, setRows] = useState<AlphaRow[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [screenUnsubmitted, setScreenUnsubmitted] = useState(false);
  const [selected, setSelected] = useState<string | null>(() => take<string>('alphas.open'));
  // An alpha opened from elsewhere may be outside the filters: read its own row.
  const [detailRow, setDetailRow] = useState<AlphaRow | null>(null);
  useEffect(() => {
    setDetailRow(null);
    if (!selected) return;
    let live = true;
    api
      .alphas({ ids: [selected], limit: 1 })
      .then((r) => live && setDetailRow(r[0] ?? null))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [selected, rows]);
  // Opened from elsewhere (the command palette) while this screen shows.
  useEffect(() => {
    const open = () => {
      const id = take<string>('alphas.open');
      if (id) { setDestination(null); setRepairAlpha(null); setSelected(id); }
    };
    window.addEventListener('pw:alphas-open', open);
    return () => window.removeEventListener('pw:alphas-open', open);
  }, [setDestination]);
  const [syncingPnl, setSyncingPnl] = useState(false);
  const [detailVersion, setDetailVersion] = useState(0);
  // The table draws only the rows in view (and a few around them).
  const tableRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(600);
  // The height a row really has (fonts and themes differ), measured once rows are drawn.
  const [rowH, setRowH] = useState(ROW_H);
  useLayoutEffect(() => {
    const tr = tableRef.current?.querySelector<HTMLTableRowElement>('tbody tr:not([aria-hidden])');
    const h = tr ? Math.round(tr.getBoundingClientRect().height) : 0;
    if (h > 0 && Math.abs(h - rowH) > 0) setRowH(h);
  });
  useEffect(() => {
    const el = tableRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => setViewH(el.clientHeight));
    ro.observe(el);
    setViewH(el.clientHeight);
    return () => ro.disconnect();
  }, [!!rows && rows.length > 0]); // eslint-disable-line react-hooks/exhaustive-deps

  const parsedSharpe = Number(minSharpe);
  const query: AlphaFilter = { ...filter, ids: shortlistIds ?? filter.ids, limit: PAGE, offset: null, minSharpe: minSharpe.trim() && Number.isFinite(parsedSharpe) ? parsedSharpe : null, codeContains: code.trim() || null };
  const queryKey = JSON.stringify(query);
  // How many the filters match, and how many rows are loaded (more load as the list scrolls).
  const [matching, setMatching] = useState<number | null>(null);
  const loaded = useRef(0);
  const loadingMore = useRef(false);
  const lastKey = useRef(queryKey);
  const load = useCallback(() => {
    const q = JSON.parse(queryKey) as AlphaFilter;
    // A refresh keeps as many rows as were loaded; new filters start from the top.
    const keep = lastKey.current === queryKey ? Math.max(PAGE, loaded.current) : PAGE;
    if (lastKey.current !== queryKey) {
      lastKey.current = queryKey;
      tableRef.current?.scrollTo({ top: 0 });
      setScrollTop(0);
    }
    (async () => {
      const out: AlphaRow[] = [];
      while (out.length < keep) {
        const page = await api.alphas({ ...q, limit: Math.min(PAGE, keep - out.length), offset: out.length });
        out.push(...page);
        if (page.length < Math.min(PAGE, keep - out.length + page.length)) break;
      }
      return out;
    })()
      .then((r) => {
        if (lastKey.current !== queryKey) return;
        loaded.current = r.length;
        setRows(r);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
    api
      .alphasMatching(q)
      .then((count) => { if (lastKey.current === queryKey) setMatching(count); })
      .catch(() => { if (lastKey.current === queryKey) setMatching(null); });
    api
      .alphaTags()
      .then(setTags)
      .catch(() => undefined);
  }, [queryKey]);

  async function exportList() {
    setExporting(true);
    try {
      const x = await api.alphasExport(checked.length ? { ids: checked, order: query.order, limit: null } : query);
      toast.success(`Wrote ${fmtInt(x.rows)} alpha${x.rows === 1 ? '' : 's'} to ${x.path}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setExporting(false);
    }
  }

  function saveView() {
    const name = viewName.trim();
    if (!name) return;
    setViews([...views.filter((v) => v.name !== name), { name, filter, minSharpe, code }]);
    setNaming(false);
    setViewName('');
    toast.success(`View “${name}” saved`);
  }
  function openView(name: string) {
    const v = views.find((x) => x.name === name);
    if (!v) return;
    setFilter(v.filter);
    setMinSharpe(v.minSharpe);
    setCode(v.code);
  }
  const toggle = (id: string) => setChecked((c) => (c.includes(id) ? c.filter((x) => x !== id) : [...c, id]));

  // Read again each time Alphas shows (fetches and submissions change the list elsewhere).
  const screenActive = useScreenActive();
  const [failedById, setFailedById] = useState<Map<string, number>>(() => new Map());
  useEffect(() => {
    if (!screenActive) return;
    const id = setTimeout(load, 120);
    return () => clearTimeout(id);
  }, [load, screenActive]);

  // The rows in view, and the next page once the view nears the end of what is loaded.
  const total = rows?.length ?? 0;
  const first = Math.max(0, Math.floor(scrollTop / rowH) - OVERSCAN);
  const last = Math.min(total, Math.ceil((scrollTop + viewH) / rowH) + OVERSCAN);
  const badgePage = Math.floor(first / 150) * 150;
  useEffect(() => {
    if (!rows?.length || !screenActive || destination?.id === 'repair' || !inTauri) return;
    let live = true;
    const alphaIds = rows.slice(badgePage, badgePage + 300).map((row) => row.alphaId);
    void invoke<[string, number][]>('research_failed_checks', { alphaIds }).then((counts) => {
      if (live) setFailedById(new Map(counts));
    }).catch(() => undefined);
    return () => { live = false; };
  }, [rows, badgePage, detailVersion, screenActive, destination?.id]);
  useEffect(() => {
    if (!rows || loadingMore.current || last < rows.length - 50) return;
    if (matching === null || rows.length >= Math.min(matching, MAX_ROWS)) return;
    loadingMore.current = true;
    const key = queryKey;
    const q = JSON.parse(key) as AlphaFilter;
    api
      .alphas({ ...q, limit: Math.min(PAGE, MAX_ROWS - rows.length), offset: rows.length })
      .then((page) => {
        if (lastKey.current !== key) return;
        setRows((r) => {
          const next = [...(r ?? []), ...page];
          loaded.current = next.length;
          return next;
        });
      })
      .catch((e) => toast.error(errorMessage(e)))
      .finally(() => {
        loadingMore.current = false;
      });
  }, [last, rows, matching, queryKey]);

  /**
   * Fetches submitted alphas and their live daily PnL as a resumable Queue job.
   */
  async function sync(set: AlphaSet) {
    setSyncing(true);
    try {
      const id = await api.syncQueue({ job: 'alphas', full: false, scope: {}, set });
      toast(`Fetching your ${set} alphas in the background. Track it in Queue.`);
      for (let i = 0; i < 900; i++) {
        await new Promise((r) => setTimeout(r, 2000));
        const job = (await api.dataOverview()).jobs.find((t) => t.id === id);
        if (!job || job.state === 'done' || job.state === 'failed' || job.state === 'cancelled') {
          if (job?.state === 'done') toast.success(job.progress.message || 'Fetched.');
          else if (job?.state === 'failed') toast.error(job.lastError ?? 'The fetch failed; see Queue.');
          break;
        }
        load();
      }
      onSynced();
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSyncing(false);
    }
  }

  /** Daily PnL for up to 500 alphas that lack it, newest first. BRAIN paces this at a few requests a second. */
  async function syncPnl() {
    setSyncingPnl(true);
    try {
      const r = await api.syncPnl(500, []);
      const left = r.alphas - r.withPnl;
      const notes = [
        r.notReady ? `${fmtInt(r.notReady)} still being computed by BRAIN` : null,
        r.unavailable ? `${fmtInt(r.unavailable)} without PnL on BRAIN` : null,
        r.failed ? `${fmtInt(r.failed)} failed` : null,
        left > 0 ? `${fmtInt(left)} left: run again` : null,
      ].filter(Boolean);
      const text = `Stored daily PnL for ${fmtInt(r.stored)} of ${fmtInt(r.requested)} alpha${r.requested === 1 ? '' : 's'} in ${fmtInt(r.requests)} request${r.requests === 1 ? '' : 's'}${notes.length ? ` · ${notes.join(' · ')}` : ''}`;
      if (r.rateLimited) toast.error(`${text}. BRAIN asked us to slow down; the next run resumes.`);
      else toast.success(text);
      onSynced();
      setDetailVersion((v) => v + 1);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSyncingPnl(false);
    }
  }

  const coverage = pnl && pnl.alphas ? ` · ${fmtInt(pnl.withSeries)} of ${fmtInt(pnl.alphas)} with daily PnL` : '';
  if (destination?.id === 'repair') return <div className="flex h-full min-h-0 flex-col gap-3">
    <PageHeader title="Alpha Repair" actions={<Button size="sm" variant="outline" onClick={() => { setRepairAlpha(null); setDestination(null); }}>Alpha warehouse</Button>} />
    <div className="min-h-0 flex-1 overflow-y-auto"><RepairInbox onOpen={setRepairAlpha} /></div>
    {repairAlpha ? <RepairChecks key={repairAlpha} alphaId={repairAlpha} close={() => setRepairAlpha(null)}
      onWorkbench={onOpenWorkbench ? (expression, settings) => { sendToWorkbench({ expression, settings }); setRepairAlpha(null); onOpenWorkbench(); } : undefined}
      onFields={onOpenWorkbench ? () => { sendToDecorrelate(repairAlpha); setRepairAlpha(null); onOpenWorkbench(); } : undefined} /> : null}
  </div>;
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader
        title="Alphas"
        subtitle={syncedUntil ? `Local warehouse · synced ${fmtAgo(Date.parse(syncedUntil))}${coverage}` : 'Local warehouse · not synced yet'}
        actions={
          <>
            <Button variant="outline" onClick={() => setScreenUnsubmitted(true)}>Screen unsubmitted</Button>
            <Button variant="outline" onClick={() => setDestination({ id: 'repair' })}>Alpha Repair</Button>
            <Button variant="outline" onClick={() => setShortlists(true)}><Bookmark className="h-4 w-4" aria-hidden="true" /> Shortlists</Button>
            <Button
              variant="ghost"
              onClick={syncPnl}
              loading={syncingPnl}
              disabled={!syncedUntil || syncing}
              title="Download daily PnL for up to 500 alphas that lack it, newest first. API calls only, never simulations."
            >
              {!syncingPnl ? <LineChart className="h-4 w-4" aria-hidden="true" /> : null} Sync PnL
            </Button>
            <Button variant="accent" onClick={() => sync('submitted')} loading={syncing} title="Your submitted alphas; live ones with their daily PnL">
              {!syncing ? <RefreshCw className="h-4 w-4" aria-hidden="true" /> : null} Fetch submitted
            </Button>
          </>
        }
      />
      {screenUnsubmitted ? <UnsubmittedScreen scope={{ region: filter.region, delay: filter.delay, universe: filter.universe }}
        close={() => setScreenUnsubmitted(false)} openAlpha={(id) => { setScreenUnsubmitted(false); setSelected(id); }} /> : null}
      <ScreenGuide id="alphas" needs={['alphas']} steps={['Filter your alphas (submitted are fetched by default)', 'Open one for its PnL, checks and correlations', 'Submit from its checklist when it passes']} />
      <Card className="grid grid-cols-2 gap-x-3 gap-y-2 p-3 md:grid-cols-4 xl:grid-cols-9">
        <Field label="Type">
          <NativeSelect value={filter.kind ?? ''} onChange={(e) => setFilter({ ...filter, kind: (e.target.value || null) as AlphaFilter['kind'] })}>
            <option value="">All types</option>
            <option value="REGULAR">Regular alphas</option>
            <option value="SUPER">SuperAlphas</option>
          </NativeSelect>
        </Field>
        <Field label="Region">
          <NativeSelect value={filter.region ?? ''} onChange={(e) => setFilter({ ...filter, region: e.target.value || null })}>
            <option value="">All</option>
            {[...new Set([...regions, ...(rows ?? []).map((r) => r.region).filter((r): r is string => !!r)])].map((r) => <option key={r}>{r}</option>)}
          </NativeSelect>
        </Field>
        <Field label="Status">
          <NativeSelect value={filter.status ?? ''} onChange={(e) => setFilter({ ...filter, status: e.target.value || null })}>
            <option value="">All</option>
            <option value="UNSUBMITTED">Unsubmitted</option>
            <option value="ACTIVE">Active</option>
            <option value="DECOMMISSIONED">Decommissioned</option>
          </NativeSelect>
        </Field>
        <Field label="Min Sharpe (IS)">
          <Input inputMode="decimal" placeholder="1.25" value={minSharpe} onChange={(e) => setMinSharpe(e.target.value)} />
        </Field>
        <Field label="Code contains">
          <Input placeholder="ts_delta" value={code} onChange={(e) => setCode(e.target.value)} className="font-data" />
        </Field>
        <Field label="Tag">
          <NativeSelect value={filter.tag ?? ''} onChange={(e) => setFilter({ ...filter, tag: e.target.value || null })}>
            <option value="">Any</option>
            {tags.map((t) => (
              <option key={t.tag} value={t.tag}>
                {t.tag} ({t.alphas})
              </option>
            ))}
          </NativeSelect>
        </Field>
        <Field label="Colour">
          <NativeSelect value={filter.color ?? ''} onChange={(e) => setFilter({ ...filter, color: e.target.value || null })}>
            <option value="">Any</option>
            <option value="NONE">None</option>
            {COLORS.map((c) => (
              <option key={c} value={c}>
                {c.toLowerCase()}
              </option>
            ))}
          </NativeSelect>
        </Field>
        <Field label="Sort">
          <NativeSelect value={filter.order} onChange={(e) => setFilter({ ...filter, order: e.target.value as AlphaOrder })}>
            <option value="newest">Newest first</option>
            <option value="oldest">Oldest first</option>
            <option value="sharpeDesc">Sharpe, high to low</option>
            <option value="fitnessDesc">Fitness, high to low</option>
          </NativeSelect>
        </Field>
        <Field label="Saved views">
          {naming ? (
            <div className="flex gap-1">
              <Input autoFocus aria-label="View name" placeholder="Name" value={viewName} onChange={(e) => setViewName(e.target.value)} onKeyDown={(e) => (e.key === 'Enter' ? saveView() : e.key === 'Escape' ? setNaming(false) : undefined)} />
              <Button size="icon" variant="ghost" onClick={saveView} aria-label="Save the view" disabled={!viewName.trim()}>
                <Bookmark className="h-4 w-4" aria-hidden="true" />
              </Button>
            </div>
          ) : (
            <div className="flex gap-1">
              <NativeSelect aria-label="Open a saved view" value="" onChange={(e) => (e.target.value === '__save__' ? setNaming(true) : openView(e.target.value))}>
                <option value="">{views.length ? `${views.length} saved` : 'None yet'}</option>
                {views.map((v) => (
                  <option key={v.name} value={v.name}>
                    {v.name}
                  </option>
                ))}
                <option value="__save__">Save these filters…</option>
              </NativeSelect>
              {views.length ? (
                <Button size="icon" variant="ghost" title="Forget the last saved view" aria-label="Forget the last saved view" onClick={() => setViews(views.slice(0, -1))}>
                  <Trash2 className="h-4 w-4" aria-hidden="true" />
                </Button>
              ) : null}
            </div>
          )}
        </Field>
      </Card>
      <Card flat className="flex flex-wrap items-center justify-between gap-2 p-2">
        <div className="flex flex-wrap items-center gap-2 text-xs text-md">
          <Badge variant="accent">{matching == null ? '…' : fmtInt(matching)} matches</Badge>
          <span>{fmtInt(rows?.length ?? 0)} loaded</span>
          {checked.length ? <Badge variant="neutral">{checked.length} selected</Badge> : null}
        </div>
        <Button size="sm" variant="outline" onClick={() => setAdvanced(true)}>More filters</Button>
      </Card>
      <Drawer title="Alpha filters" open={advanced} onClose={() => setAdvanced(false)}>
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="Delay"><NativeSelect value={filter.delay ?? ''} onChange={(e) => setFilter({ ...filter, delay: e.target.value === '' ? null : Number(e.target.value) })}>
            <option value="">Any delay</option><option value={0}>D0</option><option value={1}>D1</option>
          </NativeSelect></Field>
          <Field label="Universe"><Input value={filter.universe ?? ''} placeholder="TOP3000" onChange={(e) => setFilter({ ...filter, universe: e.target.value.toUpperCase() || null })} /></Field>
          <Field label="Minimum fitness"><Input type="number" step="0.05" value={filter.minFitness ?? ''} onChange={(e) => setFilter({ ...filter, minFitness: e.target.value === '' ? null : Number(e.target.value) })} /></Field>
          <Field label="Name contains"><Input value={filter.nameContains ?? ''} onChange={(e) => setFilter({ ...filter, nameContains: e.target.value || null })} /></Field>
          <Field label="Submitted from"><Input type="date" value={filter.submittedFrom ?? ''} max={filter.submittedThrough ?? undefined} onChange={(e) => setFilter({ ...filter, submittedFrom: e.target.value || null })} /></Field>
          <Field label="Submitted through"><Input type="date" value={filter.submittedThrough ?? ''} min={filter.submittedFrom ?? undefined} onChange={(e) => setFilter({ ...filter, submittedThrough: e.target.value || null })} /></Field>
        </div>
        <Button size="sm" variant="ghost" className="mt-3" onClick={() => setFilter({ ...filter, delay: null, universe: null, minFitness: null, nameContains: null, submittedFrom: null, submittedThrough: null })}>Clear additional filters</Button>
      </Drawer>
      {shortlistIds ? <div className="flex items-center gap-2 text-xs text-md"><Badge variant="accent">Shortlist · {shortlistIds.length} IDs</Badge><Button size="sm" variant="ghost" onClick={() => setShortlistIds(null)}>Clear shortlist filter</Button></div> : null}
      <Drawer title="Alpha shortlists" open={shortlists} onClose={() => setShortlists(false)}>
        <Shortlists accountId={accountId} checked={checked} onOpen={(id) => { setShortlists(false); setSelected(id); }} onSelect={(ids) => {
          setFilter({ order: 'newest' });
          setMinSharpe('');
          setCode('');
          setChecked([]);
          setSelected(null);
          setPanel(null);
          setShortlistIds(ids);
          setShortlists(false);
        }} />
      </Drawer>

      {/* An opened alpha takes the list's place (the list keeps its scroll position underneath). */}
      {selected ? (
        <div key={selected} className="ah-step-forward min-h-0 flex-1 overflow-y-auto">
          <AlphaDetail
            alphaId={selected}
            refresh={detailVersion}
            row={rows?.find((r) => r.alphaId === selected) ?? detailRow ?? undefined}
            onClose={() => setSelected(null)}
            onSelect={setSelected}
            onPnlSynced={onSynced}
            onOpenWorkbench={onOpenWorkbench}
            onChanged={load}
          />
        </div>
      ) : panel === 'compare' ? (
        <div className="ah-step-forward min-h-0 flex-1 overflow-y-auto">
          <Compare ids={checked} onClose={() => setPanel(null)} onOpen={(id) => { setPanel(null); setSelected(id); }} />
        </div>
      ) : panel === 'edit' ? (
        <div className="ah-step-forward min-h-0 flex-1 overflow-y-auto">
          <BulkEdit rows={(rows ?? []).filter((r) => checked.includes(r.alphaId))} onClose={() => setPanel(null)} onDone={load} />
        </div>
      ) : null}
      <div className={cn('flex min-h-0 flex-1 flex-col gap-4', selected || panel ? 'hidden' : 'ah-step-back')}>
      {error ? <ErrorState title="Could not read the warehouse" body={error} onRetry={load} /> : null}
      {rows === null ? (
        <Skeleton className="h-72" />
      ) : rows.length === 0 && !syncedUntil ? (
        <EmptyState
          icon={<DatabaseZap aria-hidden="true" />}
          title="Fetch your alphas"
          body="Fetch submitted alphas and their live daily PnL for Portfolio. Use Screen unsubmitted for a separate date-bounded fetch and shortlist."
          actionLabel="Fetch submitted alphas"
          onAction={() => sync('submitted')}
        />
      ) : rows.length === 0 ? (
        <EmptyState title="No alphas match" body="Loosen a filter." />
      ) : (
        <div className="flex min-h-0 flex-1 flex-col border border-border bg-s1">
          {checked.length ? (
            <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border bg-accent/5 px-3 py-1.5 text-xs" role="toolbar" aria-label="Selected alphas">
              <span className="font-semibold text-accent-ink">{checked.length} selected</span>
              <Button size="sm" variant="outline" onClick={() => setPanel('compare')} disabled={checked.length < 2 || checked.length > 6} title={checked.length > 6 ? 'Compare up to six at a time' : 'Side by side: figures, Sharpe by year, PnL correlation'}>
                <GitCompare className="h-3.5 w-3.5" aria-hidden="true" /> Compare
              </Button>
              <Button size="sm" variant="outline" onClick={() => setPanel('edit')} title="Colour, tags, name or description on BRAIN, for all of them">
                <Tags className="h-3.5 w-3.5" aria-hidden="true" /> Edit
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setChecked([])}>
                Clear
              </Button>
            </div>
          ) : null}
          <div ref={tableRef} className="min-h-0 overflow-y-auto" onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}>
          <table className="w-full table-fixed border-collapse text-sm">
            <thead className="sticky top-0 z-[1] bg-s2">
              <tr>
                <th className="w-9 border-b border-border px-2 py-2.5">
                  <input
                    type="checkbox"
                    className="ah-focus-ring h-4 w-4 accent-accent"
                    aria-label="Select every alpha loaded"
                    title="Every alpha loaded so far"
                    checked={rows.length > 0 && rows.every((r) => checked.includes(r.alphaId))}
                    onChange={(e) => setChecked(e.target.checked ? rows.map((r) => r.alphaId) : [])}
                  />
                </th>
                {['Alpha', 'Scope', 'Sharpe', 'Fitness', 'Turnover', 'Returns', 'Status', 'Code'].map((h, i) => (
                  <th key={h} className={cn('border-b border-border px-3 py-2.5 font-body text-[11px] font-semibold uppercase tracking-widest text-lo', ['w-28', 'w-36', 'w-20', 'w-20', 'w-24', 'w-24', 'w-36', ''][i], i >= 2 && i <= 5 ? 'text-right' : 'text-left', i === 1 && 'hidden md:table-cell', (i === 4 || i === 5) && 'hidden lg:table-cell')}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {first > 0 ? <tr aria-hidden="true" style={{ height: first * rowH }} /> : null}
              {rows.slice(first, last).map((a) => (
                <tr
                  key={a.alphaId}
                  style={{ height: rowH }}
                  tabIndex={0}
                  aria-selected={selected === a.alphaId}
                  onClick={() => setSelected(a.alphaId)}
                  onKeyDown={(e) => e.key === 'Enter' && setSelected(a.alphaId)}
                  className={cn('group ah-focus-ring cursor-pointer border-b border-border last:border-0 hover:bg-s2', selected === a.alphaId && 'bg-accent/10')}
                >
                  <td className="px-2 py-2" onClick={(e) => e.stopPropagation()}>
                    <input type="checkbox" className="ah-focus-ring h-4 w-4 accent-accent" aria-label={`Select ${a.alphaId}`} checked={checked.includes(a.alphaId)} onChange={() => toggle(a.alphaId)} />
                  </td>
                  <td className="truncate px-3 py-2 font-data text-xs text-hi" title={[a.alphaId, a.name, a.tags.join(' ')].filter(Boolean).join(' · ')}>
                    <span className="inline-flex max-w-full items-center gap-1.5">
                      <Swatch color={a.color} />
                      <span className="truncate">{a.alphaId}</span>
                      {failedById.has(a.alphaId) ? <button type="button" onClick={(e) => { e.stopPropagation(); openWorkspace('repair', a.alphaId); }} className="shrink-0 rounded-sm px-1 text-[10px] text-danger-ink hover:bg-s2" title="Open failed checks">{failedById.get(a.alphaId)} failed</button> : null}
                      <button
                        type="button"
                        className="ah-focus-ring shrink-0 text-lo opacity-0 hover:text-hi focus:opacity-100 group-hover:opacity-100"
                        title="Copy the alpha id"
                        aria-label={`Copy alpha id ${a.alphaId}`}
                        onClick={(e) => {
                          e.stopPropagation();
                          copyText(a.alphaId, 'the alpha id');
                        }}
                      >
                        <Copy className="h-3 w-3" aria-hidden="true" />
                      </button>
                    </span>
                  </td>
                  <td className="hidden truncate px-3 py-2 font-data text-xs text-md md:table-cell">{[a.region, a.delay, a.universe].filter((x) => x != null).join('·')}</td>
                  <td className={cn('px-3 py-2 text-right font-data text-xs', (a.is?.sharpe ?? 0) >= 1.25 ? 'text-success-ink' : 'text-hi')}>{fmt(a.is?.sharpe)}</td>
                  <td className="px-3 py-2 text-right font-data text-xs text-hi">{fmt(a.is?.fitness)}</td>
                  <td className="hidden px-3 py-2 text-right font-data text-xs text-hi lg:table-cell">{a.is?.turnover == null ? '—' : `${(a.is.turnover * 100).toFixed(1)}%`}</td>
                  <td className="hidden px-3 py-2 text-right font-data text-xs text-hi lg:table-cell">{a.is?.returns == null ? '—' : `${(a.is.returns * 100).toFixed(1)}%`}</td>
                  <td className="truncate px-3 py-2"><Badge variant={statusVariant(a.status)}>{a.status ?? '?'}</Badge></td>
                  <td className="truncate px-3 py-2 font-data text-xs text-md" title={codeText(a)}>
                    <button
                      type="button"
                      className="ah-focus-ring mr-1.5 text-lo opacity-0 hover:text-hi focus:opacity-100 group-hover:opacity-100"
                      title="Copy the expression"
                      aria-label={`Copy the expression of ${a.alphaId}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        copyText(codeText(a), 'the expression');
                      }}
                    >
                      <Copy className="inline h-3 w-3" aria-hidden="true" />
                    </button>
                    {isSuper(a) ? <Layers className="mr-1.5 inline h-3.5 w-3.5 text-gold-ink" aria-label="SuperAlpha" /> : null}
                    {codeText(a)}
                  </td>
                </tr>
              ))}
              {last < rows.length ? <tr aria-hidden="true" style={{ height: (rows.length - last) * rowH }} /> : null}
            </tbody>
          </table>
          </div>
          <div className="flex shrink-0 items-center justify-between gap-3 border-t border-border bg-s2 px-4 py-1.5">
            <p className="truncate font-body text-[11px] uppercase tracking-widest text-lo">
              {matching !== null && matching > rows.length
                ? `${fmtInt(rows.length)} of ${fmtInt(matching)} loaded · ${rows.length >= MAX_ROWS ? `the first ${fmtInt(MAX_ROWS)}; narrow the filters for the rest` : 'more load as you scroll'}`
                : `${fmtInt(rows.length)} alpha${rows.length === 1 ? '' : 's'}`}{' '}
              · click a row to open it, tick rows to compare or edit them
            </p>
            <Button size="sm" variant="ghost" onClick={exportList} loading={exporting} title={checked.length ? 'Write the selected alphas to a CSV file in the exports folder' : 'Write every alpha these filters list (not only the rows shown) to a CSV file in the exports folder'}>
              {!exporting ? <Download className="h-3.5 w-3.5" aria-hidden="true" /> : null} Export {checked.length ? `${checked.length} selected` : 'CSV'}
            </Button>
          </div>
        </div>
      )}
      </div>
    </div>
  );
}
