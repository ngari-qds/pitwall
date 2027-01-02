import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button, Callout, Card, Checkbox, Field, Input, NativeSelect } from '@pitwall/ui';
import { Activity, BookOpen, FlaskConical, ListChecks, Search } from 'lucide-react';
import { errorMessage, type AlphaRow, type CheckRow, type ManualTrial, type Queued } from '../../ipc';
import { cumulative, fmtDay } from '../../lib/series';
import { stats } from '../../lib/researchEvidence';
import { Drawer } from '../../components/Drawer';
import { ExperimentEvidence } from '../../components/ExperimentEvidence';
import { takeChinaLabTarget } from '../../lib/workbenchDraft';
import { useScreenActive } from '../../lib/screenActive';
import { SubmitReview } from '../race/SubmitReview';

type Stats = {
  sharpe?: number; fitness?: number; returns?: number; drawdown?: number; turnover?: number;
  longCount?: number; shortCount?: number; checks?: { name: string; value?: number | string; result?: string }[];
};
type Pair = {
  days: number[]; baseline: number[]; inverse: number[]; symmetric: number[]; antisymmetric: number[];
  baselineOnlyDays: number; inverseOnlyDays: number;
};
type SavedRun = { id: string; sharpe: number | null; fitness: number | null };
type BrowsePage = { rows: AlphaRow[]; more: boolean };
type Report = {
  baseline: string; inverse: string | null; baselineExpression: string; inverseExpression: string;
  settings: Record<string, unknown>; fieldsInScope: number; catalogChecked: boolean;
  variants: { method: string; expression: string; family: string; settings?: Record<string, unknown> }[];
  baselineStats?: Stats; inverseStats?: Stats; savedInverses: SavedRun[]; savedTransfers: SavedRun[];
  pair?: Pair; notes: string[];
  transfer?: { id: string; stats?: Stats; days: number; start?: number; end?: number; originalPnl?: number; transferPnl?: number };
  top2000uFields: number; datasets: string[]; proxyExpression?: string;
  neutralizations: string[]; offeredUniverses: string[];
};

const DATASETS = ['model14', 'model25', 'model26', 'model31', 'model53', 'model122', 'fundamental5', 'fundamental17', 'fundamental27', 'analyst14', 'analyst17'];
const REFERENCE = { 0: { sharpe: 3.49, returns: 0.12, fitness: 1.5 }, 1: { sharpe: 2.07, returns: 0.08, fitness: 1.0 } } as const;

function MarketGuide({ report }: { report?: Report }) {
  const delay = report?.settings.delay;
  const target = delay === 0 || delay === 1 ? REFERENCE[delay] : undefined;
  return <div className="grid items-start gap-2 xl:grid-cols-3">
    <Card flat className="grid gap-2 p-3 text-xs">
      <h3 className="text-sm font-semibold">TOP2000U transfer</h3>
      <p>Keep the original expression, delay and all other settings fixed. Use a saved TOP2000 or TOP3000 alpha as the original, then a saved TOP2000U run as the control.</p>
      <p className="text-md">{report ? `${report.top2000uFields.toLocaleString()} TOP2000U fields cached for this delay.` : 'Inspect a saved run to read its account scope.'}</p>
      {report ? <p>Cached access · {report.offeredUniverses.join(', ') || 'unverified'}</p> : null}
      <p>Compare retention of Sharpe and return on comparable evidence. Check the robust-universe and subuniverse results before judging a transfer.</p>
    </Card>
    <Card flat className="grid gap-2 p-3 text-xs">
      <h3 className="text-sm font-semibold">BRAIN guide reference bars</h3>
      <p className="text-md">From the supplied China reference. Use current BRAIN checks for eligibility.</p>
      <p>D1 · Sharpe 2.07 · return 8% · fitness 1.0</p><p>D0 · Sharpe 3.49 · return 12% · fitness 1.5</p>
      {target ? <p>Saved result versus D{String(delay)} reference · Δ Sharpe {number(report?.baselineStats?.sharpe == null ? null : report.baselineStats.sharpe - target.sharpe)} · Δ fitness {number(report?.baselineStats?.fitness == null ? null : report.baselineStats.fitness - target.fitness)} · Δ return {number(report?.baselineStats?.returns == null ? null : (report.baselineStats.returns - target.returns) * 100)} pp.</p> : null}
    </Card>
    <Card flat className="grid gap-2 p-3 text-xs">
      <h3 className="text-sm font-semibold">CSI 1000-style size control</h3>
      <p>Use the BRAIN guide’s 10th–60th percentile capitalization band as a proxy. The reference uses CHN D0 TOP2000 with neutralization and truncation off.</p>
      <p className="text-md">The proxy does not reproduce the index’s historical constituents, float weights or rebalances.</p>
      {report?.proxyExpression ? <Field label="Catalog-checked proxy in the saved scope"><Input readOnly value={report.proxyExpression} /></Field> : <p className="text-md">Inspect a CHN D0 TOP2000 or TOP2000U run with a synced cap field. The queued control inherits the saved portfolio settings.</p>}
    </Card>
    <Card flat className="grid gap-2 p-3 text-xs xl:col-span-2">
      <h3 className="text-sm font-semibold">Dataset ideas from the BRAIN guide</h3>
      <div className="flex flex-wrap gap-1">{DATASETS.map((dataset) => <span key={dataset} className="rounded-sm border border-border px-2 py-1 font-data">{dataset} · {report?.datasets.includes(dataset) ? 'cached' : 'unverified'}</span>)}</div>
      <p className="text-md">Cached means fields from the dataset are visible for the exact saved scope. Check publication lags and coverage before use.</p>
    </Card>
    <Card flat className="grid gap-2 p-3 text-xs"><h3 className="text-sm font-semibold">Execution controls</h3>
      <p>Audit price limits, IPO exceptions, suspensions and short eligibility by exchange, board, and effective date. Run a separate settings control for risk-handled neutralization and a turnover or latency stress.</p>
      {report ? <p>Cached neutralizations · {report.neutralizations.join(', ') || 'unverified'}</p> : null}
      <p className="text-md">Use realized holdings, fills and costs only when the account exposes those records. Sign inversion alone measures asymmetry.</p>
    </Card>
  </div>;
}

const LINES = [
  { key: 'baseline', label: 'Original', color: '#4c9ff5' },
  { key: 'inverse', label: 'Inverse', color: '#f28663' },
  { key: 'symmetric', label: 'Symmetric', color: '#aa79db' },
  { key: 'antisymmetric', label: 'Antisymmetric', color: '#46b99c' },
] as const;

const number = (value: number | string | null | undefined) => value == null ? '—'
  : typeof value === 'number' ? value.toLocaleString(undefined, { maximumFractionDigits: 4 }) : value;
const percent = (value?: number | null) => value == null ? '—' : `${number(value * 100)}%`;

function SavedRunPicker({ onPick }: { onPick: (id: string) => void }) {
  const [search, setSearch] = useState('');
  const [delay, setDelay] = useState('');
  const [universe, setUniverse] = useState('');
  const [order, setOrder] = useState('newest');
  const [offset, setOffset] = useState(0);
  const [result, setResult] = useState<BrowsePage>();
  const [loadError, setLoadError] = useState('');
  useEffect(() => {
    let current = true;
    const timer = window.setTimeout(() => {
      setResult(undefined);
      setLoadError('');
      void invoke<BrowsePage>('china_lab_browse', {
        request: { search, delay: delay === '' ? null : Number(delay), universe: universe || null, order, offset },
      }).then((page) => { if (current) setResult(page); })
        .catch((cause) => { if (current) setLoadError(errorMessage(cause)); });
    }, search ? 180 : 0);
    return () => { current = false; window.clearTimeout(timer); };
  }, [search, delay, universe, order, offset]);

  return <div className="grid min-w-0 gap-2">
    <Input aria-label="Find a saved China alpha" placeholder="Search ID, name or expression" autoFocus value={search} onChange={(e) => { setSearch(e.target.value); setOffset(0); setResult(undefined); }} />
    <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
      <NativeSelect aria-label="Filter by delay" value={delay} onChange={(e) => { setDelay(e.target.value); setOffset(0); setResult(undefined); }}>
        <option value="">All delays</option><option value="0">D0</option><option value="1">D1</option>
      </NativeSelect>
      <NativeSelect aria-label="Filter by universe" value={universe} onChange={(e) => { setUniverse(e.target.value); setOffset(0); setResult(undefined); }}>
        <option value="">All universes</option><option>TOP2000U</option><option>TOP2000</option><option>TOP3000</option>
      </NativeSelect>
      <NativeSelect aria-label="Sort saved runs" className="col-span-2 sm:col-span-1" value={order} onChange={(e) => { setOrder(e.target.value); setOffset(0); setResult(undefined); }}>
        <option value="newest">Latest first</option><option value="sharpeDesc">Best Sharpe</option><option value="fitnessDesc">Best fitness</option>
      </NativeSelect>
    </div>
    {loadError ? <Callout tone="danger">{loadError}</Callout> : null}
    {!result && !loadError ? <p role="status" className="text-xs text-md">Loading saved CHN runs…</p> : null}
    {result?.rows.length === 0 ? <Callout tone="gold">No saved runs match. Clear filters or sync CHN alpha records in Alphas.</Callout> : null}
    {result?.rows.map((row) => <button key={row.alphaId} type="button" onClick={() => onPick(row.alphaId)}
      className="grid min-w-0 gap-1 rounded-sm border border-border bg-s2 p-2 text-left hover:border-accent focus-visible:outline focus-visible:outline-accent">
      <span className="flex min-w-0 items-center justify-between gap-2 text-sm"><strong className="truncate">{row.name || row.alphaId}</strong><span className="shrink-0 font-data text-xs text-md">{row.alphaId} · D{row.delay} {row.universe}</span></span>
      <code className="truncate text-xs text-md" title={row.code ?? undefined}>{row.code}</code>
      <span className="text-xs text-lo">Sharpe {number(row.is?.sharpe)} · Fitness {number(row.is?.fitness)} · Turnover {percent(row.is?.turnover)}{row.status ? ` · ${row.status}` : ''}</span>
    </button>)}
    {result ? <div className="flex items-center justify-between gap-2 text-xs text-md">
      <Button size="sm" variant="outline" disabled={offset === 0} onClick={() => { setOffset(offset - 24); setResult(undefined); }}>Previous</Button>
      {result.rows.length ? <span>{offset + 1}–{offset + result.rows.length}</span> : null}
      <Button size="sm" variant="outline" disabled={!result.more} onClick={() => { setOffset(offset + 24); setResult(undefined); }}>Next</Button>
    </div> : null}
  </div>;
}

function PairChart({ pair: fullPair, baseline, inverse }: { pair: Pair; baseline: string; inverse: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [view, setView] = useState<'cumulative' | 'daily'>('cumulative');
  const [period, setPeriod] = useState(0);
  const offset = period ? Math.max(0, fullPair.days.length - period) : 0;
  const pair = useMemo(() => ({
    ...fullPair, days: fullPair.days.slice(offset), baseline: fullPair.baseline.slice(offset),
    inverse: fullPair.inverse.slice(offset), symmetric: fullPair.symmetric.slice(offset), antisymmetric: fullPair.antisymmetric.slice(offset),
  }), [fullPair, offset]);
  const n = pair.days.length;
  const bothLose = pair.baseline.filter((pnl, i) => pnl < 0 && pair.inverse[i] < 0).length;
  useEffect(() => {
    const plot = canvas.current;
    const ctx = plot?.getContext('2d');
    if (!plot || !ctx) return;
    const values = LINES.map(({ key }) => view === 'daily' ? pair[key] : cumulative(pair[key]));
    let low = 0;
    let high = 0;
    for (const line of values) for (const point of line) {
      low = Math.min(low, point);
      high = Math.max(high, point);
    }
    const scale = high - low || 1;
    const x = (i: number) => 94 + i * (plot.width - 108) / Math.max(1, n - 1);
    const y = (value: number) => 12 + (high - value) / scale * (plot.height - 24);
    ctx.clearRect(0, 0, plot.width, plot.height);
    ctx.strokeStyle = '#8090a080';
    ctx.fillStyle = '#8090a0';
    ctx.font = '12px sans-serif';
    for (const value of new Set([low, 0, high])) {
      ctx.beginPath();
      ctx.moveTo(94, y(value));
      ctx.lineTo(plot.width - 14, y(value));
      ctx.stroke();
      ctx.fillText(number(value), 5, y(value) + 4, 85);
    }
    LINES.forEach(({ color }, index) => {
      ctx.beginPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.6;
      values[index].forEach((value, i) => { if (i === 0) ctx.moveTo(x(i), y(value)); else ctx.lineTo(x(i), y(value)); });
      ctx.stroke();
    });
  }, [n, pair, view]);

  return <Card flat className="grid min-w-0 gap-2 p-3">
    <div className="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 className="font-semibold">Matched sign comparison</h3>
        <p className="text-xs text-md">BRAIN daily-pnl · {baseline} / {inverse} · {fmtDay(pair.days[0])}–{fmtDay(pair.days[n - 1])} · {n} shared dates</p>
      </div>
      <div className="flex flex-wrap gap-2"><NativeSelect aria-label="Matched trading sessions" className="w-auto" value={period} onChange={(event) => setPeriod(Number(event.target.value))}>
        <option value={0}>All shared dates</option><option value={252}>Latest 252 sessions</option><option value={504}>Latest 504 sessions</option>
      </NativeSelect><NativeSelect aria-label="P&L chart view" className="w-auto" value={view} onChange={(event) => setView(event.target.value as typeof view)}>
        <option value="cumulative">Cumulative P&L</option><option value="daily">Daily P&L</option>
      </NativeSelect></div>
    </div>
    <div className="flex flex-wrap gap-3 text-xs text-md">{LINES.map(({ key, color, label }) => <span key={key}><span aria-hidden style={{ color }}>● </span>{label}</span>)}</div>
    <canvas ref={canvas} width={900} height={225} className="w-full" role="img" aria-label={`${view} P&L on matched dates. Latest daily values are listed below.`} />
    <div className="grid grid-cols-2 gap-2 lg:grid-cols-5">
      {LINES.map(({ key, label }) => <div key={key} className="rounded-sm border border-border p-2 text-xs"><p className="text-md">{label} total</p><strong className="font-data">{number(stats(pair[key]).sum)}</strong></div>)}
      <div className="rounded-sm border border-border p-2 text-xs"><p className="text-md">Both lose</p><strong className="font-data">{percent(bothLose / n)}</strong></div>
    </div>
    <p className="text-xs text-md">Unmatched dates excluded · original {pair.baselineOnlyDays} · inverse {pair.inverseOnlyDays}. Units confirmed by the owner for this comparison.</p>
    <details className="text-xs text-md">
      <summary className="cursor-pointer">Recent matched observations</summary>
      <table className="w-full table-fixed text-right">
        <thead><tr><th className="text-left">Date</th>{LINES.map(({ key, label }) => <th key={key}>{label}</th>)}</tr></thead>
        <tbody>{pair.days.slice(-10).map((day, i, days) => <tr key={day}><td className="text-left">{fmtDay(day)}</td>{LINES.map(({ key }) => <td key={key}>{number(pair[key][n - days.length + i])}</td>)}</tr>)}</tbody>
      </table>
    </details>
  </Card>;
}

const METRICS = [['sharpe', 'Sharpe'], ['fitness', 'Fitness'], ['returns', 'Return'], ['drawdown', 'Drawdown'], ['turnover', 'Turnover'], ['longCount', 'Long count'], ['shortCount', 'Short count']] as const;
const LAB_PAGES = [['study', 'Design study', FlaskConical], ['runs', 'Simulation runs', ListChecks], ['evidence', 'Evidence', Activity], ['guide', 'China research guide', BookOpen]] as const;
const IN_FLIGHT = new Set(['planned', 'queued', 'running']);
const SETTINGS_LABELS = [['universe', 'Universe'], ['decay', 'Decay'], ['neutralization', 'Neutralization']] as const;
const metric = (key: (typeof METRICS)[number][0], row?: Stats) => ['returns', 'turnover', 'drawdown'].includes(key) ? percent(row?.[key]) : number(row?.[key]);

function settingChanges(settings: Record<string, unknown>, reference: Record<string, unknown>) {
  return SETTINGS_LABELS.flatMap(([key, label]) => settings[key] !== reference[key]
    ? [`${label} ${String(reference[key])} → ${String(settings[key])}`] : []).join(' · ');
}

export function ChinaLab() {
  const [baseline, setBaseline] = useState(() => takeChinaLabTarget() ?? '');
  const [inverse, setInverse] = useState('');
  const [transfer, setTransfer] = useState('');
  const [page, setPage] = useState<(typeof LAB_PAGES)[number][0]>('study');
  const [picker, setPicker] = useState(false);
  const [runFilter, setRunFilter] = useState('all');
  const screenActive = useScreenActive();
  const [confirmUnits, setConfirmUnits] = useState(false);
  const [evidenceUnits, setEvidenceUnits] = useState(false);
  const [report, setReport] = useState<Report>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [selected, setSelected] = useState<string[]>([]);
  const [trials, setTrials] = useState<ManualTrial[]>([]);
  const [reused, setReused] = useState<Queued[]>([]);
  const [notice, setNotice] = useState('');
  const [compareId, setCompareId] = useState<string>();
  const [checks, setChecks] = useState<{ alphaId: string; rows: CheckRow[] }>();
  const [reviewId, setReviewId] = useState<string>();
  const methods = report ? ['original', 'inverse', ...report.variants.map((variant) => variant.method)] : [];
  const pending = trials.filter((trial) => IN_FLIGHT.has(trial.state)).length;
  const visibleTrials = trials.filter((trial) => runFilter === 'all' || (runFilter === 'active' ? IN_FLIGHT.has(trial.state) : trial.state === runFilter));
  useEffect(() => {
    const open = () => {
      const id = takeChinaLabTarget();
      if (!id) return;
      setBaseline(id); setInverse(''); setTransfer(''); setConfirmUnits(false);
      setReport(undefined); setSelected([]); setTrials([]); setReused([]); setPage('study');
      setError(''); setNotice(''); setPicker(false);
    };
    window.addEventListener('pw:china-lab-target', open);
    return () => window.removeEventListener('pw:china-lab-target', open);
  }, []);
  const inspectedId = report?.baseline;
  useEffect(() => {
    if (!pending || !inspectedId || page !== 'runs' || !screenActive || busy) return;
    let current = true;
    const timer = window.setInterval(() => {
      void invoke<ManualTrial[]>('china_lab_trials', { baseline: inspectedId })
        .then((rows) => { if (current) setTrials(rows); })
        .catch((cause) => { if (current) setError(errorMessage(cause)); });
    }, 5000);
    return () => { current = false; window.clearInterval(timer); };
  }, [busy, inspectedId, page, pending, screenActive]);

  function chooseBaseline(id: string) {
    setBaseline(id); setInverse(''); setTransfer(''); setConfirmUnits(false);
    setReport(undefined); setSelected([]); setTrials([]); setReused([]);
    setError(''); setNotice(''); setPicker(false); setPage('study');
  }

  async function refreshTrials(id: string) {
    setTrials(await invoke<ManualTrial[]>('china_lab_trials', { baseline: id }));
  }

  async function inspect(target: 'study' | 'evidence' = 'study', chosen?: string) {
    setBusy(true);
    setError('');
    try {
      const next = await invoke<Report>('china_lab_inspect', { request: { baseline: chosen ?? baseline, inverse: chosen ? null : inverse.trim() || null, transfer: chosen ? null : transfer.trim() || null, confirmUnits: !chosen && confirmUnits } });
      setReport(next);
      setEvidenceUnits(!chosen && confirmUnits);
      setSelected([]);
      setPage(target);
      await refreshTrials(next.baseline);
    } catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }

  async function queue(arms: string[]) {
    if (!report || !arms.length) return;
    setBusy(true); setError(''); setNotice('');
    try {
      const result = await invoke<Queued[]>('china_lab_queue', { baseline: report.baseline, methods: arms });
      setReused(result.filter((row) => row.reused));
      const existingInverse = result.find((row) => row.expression === report.inverseExpression)?.reused?.alphaId;
      if (existingInverse) { setInverse(existingInverse); setConfirmUnits(false); }
      setNotice(`${result.filter((row) => row.jobId && !row.error).length} queued · ${result.filter((row) => row.reused).length} reused`);
      setError(result.flatMap((row) => row.error ? [row.error] : []).join(' · '));
      await refreshTrials(report.baseline);
      setPage('runs');
    } catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }

  async function fetch(id?: string) {
    if (!report) return;
    setBusy(true); setError(''); setNotice('');
    try {
      await invoke('china_lab_fetch_pnl', { ids: [...new Set(id ? [report.baseline, id] : [report.baseline, report.inverse, report.transfer?.id].filter(Boolean))] });
      if (id) {
        setCompareId(id);
      } else {
        const next = await invoke<Report>('china_lab_inspect', { request: { baseline: report.baseline, inverse: report.inverse, transfer: report.transfer?.id ?? null, confirmUnits: evidenceUnits } });
        setReport(next);
      }
      setNotice('Daily P&L fetch reviewed. Missing or cumulative-only data will be flagged in the comparison.');
    } catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }

  async function check(alphaId: string) {
    setBusy(true); setError('');
    try { setChecks({ alphaId, rows: await invoke<CheckRow[]>('china_lab_checks', { alphaId }) }); }
    catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }

  return <section className="grid h-full min-h-0 grid-rows-[auto_minmax(0,1fr)] gap-2">
    <Card className="grid gap-2 p-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div><h2 className="font-semibold">China Factor Lab</h2><p className="text-xs text-md">{report ? `${report.baseline} · CHN D${String(report.settings.delay)} · ${String(report.settings.universe)} · ${report.fieldsInScope.toLocaleString()} cached fields` : 'Compare signal direction, market controls and execution settings on CHN equity.'}</p></div>
        <Button size="sm" variant="accent" disabled={busy} onClick={() => setPicker(true)}><Search size={14} aria-hidden /> Browse saved alphas</Button>
      </div>
      <nav aria-label="China Factor Lab" className="flex flex-wrap gap-1 border-t border-border pt-2">
        {LAB_PAGES.map(([key, label, Icon]) => <Button key={key} size="sm" variant={page === key ? 'accent' : 'ghost'} aria-current={page === key ? 'page' : undefined} disabled={(key === 'runs' || key === 'evidence') && !report} onClick={() => setPage(key)}><Icon size={14} aria-hidden /> {label}{key === 'runs' && trials.length ? ` (${trials.length})` : ''}</Button>)}
      </nav>
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {notice ? <p role="status" className="text-xs text-md">{notice}</p> : null}
    </Card>
    <div className="grid min-h-0 min-w-0 content-start gap-2 overflow-y-auto pb-2">
    {page === 'study' && !report && !picker ? <Card flat className="grid min-w-0 gap-2 p-3">
      <h3 className="font-semibold">Start with a saved CHN simulation</h3>
      <p className="text-xs text-md">Pick a row to load its exact settings. Then queue a matched sign pair, a single settings control, or selected signal treatments. If the list is empty, sync CHN alphas in Alphas first.</p>
      <SavedRunPicker onPick={(id) => { chooseBaseline(id); void inspect('study', id); }} />
    </Card> : null}
    {page === 'study' ? <Card className="grid gap-2 p-3">
      <div><h3 className="font-semibold">Set up a matched study</h3><p className="text-xs text-md">Pick a saved baseline, then queue a sign pair or change one setting at a time. Use Evidence to see how both runs performed on shared trading dates.</p></div>
      <form className="grid items-end gap-2 md:grid-cols-2 xl:grid-cols-[1fr_1fr_1fr_auto]" onSubmit={(event) => { event.preventDefault(); if (!busy && baseline.trim()) void inspect(); }}>
        <Field label="Original CHN alpha ID"><Input autoComplete="off" value={baseline} disabled={busy} onChange={(event) => chooseBaseline(event.target.value)} /></Field>
        <Field label="Inverse alpha ID (optional)"><Input autoComplete="off" value={inverse} disabled={busy} onChange={(event) => { setInverse(event.target.value); setConfirmUnits(false); }} /></Field>
        <Field label="TOP2000U control ID (optional)"><Input autoComplete="off" value={transfer} disabled={busy} onChange={(event) => { setTransfer(event.target.value); setConfirmUnits(false); }} /></Field>
        <Button type="submit" variant="accent" disabled={!baseline.trim() || busy} loading={busy}>Inspect saved runs</Button>
        {inverse.trim() || transfer.trim() ? <Checkbox className="md:col-span-full" label="The daily P&L records use the same additive units and scale" disabled={busy} checked={confirmUnits} onChange={(event) => setConfirmUnits(event.target.checked)} /> : null}
      </form>
      {report ? <div className="grid gap-2 md:grid-cols-2">
        {([[report.savedInverses, 'Saved sign matches', inverse, setInverse], [report.savedTransfers, 'Saved universe controls', transfer, setTransfer]] as const).map(([matches, label, value, setValue]) => <Field key={label} label={label}>
          <NativeSelect value={matches.some(({ id }) => id === value) ? value : ''} disabled={busy || !matches.length} onChange={(e) => { setValue(e.target.value); setConfirmUnits(false); }}>
            <option value="">{matches.length ? 'Choose a verified match' : 'No indexed match found'}</option>
            {matches.map((run) => <option key={run.id} value={run.id}>{run.id} · Sharpe {number(run.sharpe)} · Fitness {number(run.fitness)}</option>)}
          </NativeSelect>
        </Field>)}
        <Button className="justify-self-start" size="sm" variant="outline" disabled={busy || (!inverse.trim() && !transfer.trim())} onClick={() => void inspect('evidence')}>Review matched runs</Button>
      </div> : null}
    </Card> : null}
    {page === 'guide' ? <MarketGuide report={report} /> : null}
    {report && page === 'evidence' ? <>
      <Card flat className="flex flex-wrap items-center justify-between gap-2 p-3">
        <div><h3 className="font-semibold">Evidence review</h3><p className="text-xs text-md">Compare the saved metrics and BRAIN checks. Use matched daily P&amp;L to measure sign asymmetry.</p></div>
        <Button size="sm" variant="outline" disabled={busy} onClick={() => void fetch()}>Fetch daily P&amp;L</Button>
      </Card>
      {report.notes.map((note) => <Callout key={note} tone="gold">{note}</Callout>)}
      {report.pair && report.inverse ? <PairChart pair={report.pair} baseline={report.baseline} inverse={report.inverse} /> : null}
      {report.pair ? <Card flat className="grid gap-2 p-3 text-xs">
        <h3 className="text-sm font-semibold">Sign asymmetry by calendar year</h3>
        <div className="grid gap-1 md:grid-cols-2 xl:grid-cols-4">{[...new Set(report.pair.days.map((day) => new Date(day * 86_400_000).getUTCFullYear()))].map((year) => {
          const pair = report.pair!;
          const indices = pair.days.flatMap((day, i) => new Date(day * 86_400_000).getUTCFullYear() === year ? [i] : []);
          const symmetric = stats(indices.map((i) => pair.symmetric[i]));
          const directional = stats(indices.map((i) => pair.antisymmetric[i]));
          const losses = indices.filter((i) => pair.baseline[i] < 0 && pair.inverse[i] < 0).length;
          return <div key={year} className="grid gap-1 rounded-sm border border-border p-2"><strong>{year} · {indices.length} days</strong><span>Symmetric {number(symmetric.sum)}</span><span>Directional {number(directional.sum)}</span><span>Both lose on {losses} days</span></div>;
        })}</div>
      </Card> : null}
      {report.transfer ? <Card flat className="grid gap-2 p-3 text-xs">
        <h3 className="text-sm font-semibold">TOP2000U matched-settings control · {report.transfer.id}</h3>
        <p>Saved Sharpe {number(report.baselineStats?.sharpe)} → {number(report.transfer.stats?.sharpe)} · return {percent(report.baselineStats?.returns)} → {percent(report.transfer.stats?.returns)} · turnover {percent(report.baselineStats?.turnover)} → {percent(report.transfer.stats?.turnover)}</p>
        {report.transfer.start != null && report.transfer.end != null ? <p>{fmtDay(report.transfer.start)} – {fmtDay(report.transfer.end)} · {report.transfer.days} shared dates · matched P&L {number(report.transfer.originalPnl)} → {number(report.transfer.transferPnl)}</p> : <p className="text-md">Matched P&L needs compatible direct daily series for both runs.</p>}
      </Card> : null}
      <div className="grid min-w-0 gap-3 xl:grid-cols-2">
        <Card className="grid min-w-0 content-start gap-2 p-3">
          <h3 className="font-semibold">Matched simulation settings</h3>
          <p className="text-xs text-md">{report.baseline} · {report.fieldsInScope} fields cached for this scope{report.inverse ? ` · ${report.inverse} matches the settings and inverse expression` : ''}</p>
          <details className="text-xs"><summary className="cursor-pointer">Saved settings and original expression</summary><pre className="whitespace-pre-wrap break-all">{JSON.stringify(report.settings, null, 2)}{'\n'}{report.baselineExpression}</pre></details>
          <Field label="Expected inverse expression"><Input readOnly value={report.inverseExpression} /></Field>
          <p className="text-xs text-md">A negative symmetric component cannot identify costs by itself. Realized holdings, fills, costs, and gross versus net attribution are unavailable in this view.</p>
        </Card>
        <Card className="grid content-start gap-2 p-3">
          <h3 className="font-semibold">Saved in-sample metrics</h3>
          {(report.baselineStats?.sharpe ?? 0) > 0 && (report.baselineStats?.returns ?? 0) > 0 ? <Button className="justify-self-start" size="sm" variant="outline" disabled={busy} onClick={() => void check(report.baseline)}>Refresh submission checks</Button> : null}
          <table className="w-full text-xs"><thead><tr className="text-left"><th>Metric</th><th>Original</th><th>Inverse</th></tr></thead>
            <tbody>{METRICS.map(([key, label]) => <tr key={key} className="border-t border-border"><td>{label}</td><td>{metric(key, report.baselineStats)}</td><td>{metric(key, report.inverseStats)}</td></tr>)}
              {['Subuniverse Sharpe', 'Production correlation'].map((label) => {
                const read = (stats?: Stats) => stats?.checks?.find(({ name }) => label === 'Subuniverse Sharpe' ? /SUB_UNIVERSE.*SHARPE|SUBUNIVERSE.*SHARPE/i.test(name) : /PROD.*CORRELATION/i.test(name));
                return <tr key={label} className="border-t border-border"><td>{label}</td><td>{number(read(report.baselineStats)?.value)}</td><td>{number(read(report.inverseStats)?.value)}</td></tr>;
              })}</tbody></table>
        </Card>
      </div>
    </> : null}
    {report && page === 'study' ? <Card className="grid min-w-0 gap-2 p-3">
        <div className="flex flex-wrap items-center justify-between gap-2"><h3 className="font-semibold">Simulation controls and treatments</h3><div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" disabled={busy || !report.catalogChecked} onClick={() => void queue(['original', 'inverse'])}>Queue matched sign pair</Button>
          <Button size="sm" variant="outline" disabled={busy || !report.catalogChecked} onClick={() => setSelected(selected.length === methods.length ? [] : methods)}>{selected.length === methods.length ? 'Clear' : 'Select all'}</Button>
          <Button size="sm" variant="accent" disabled={busy || !selected.length} onClick={() => void queue(selected)}>Queue {selected.length} selected</Button>
        </div></div>
        <p className="text-xs text-md">The original and inverse share identical settings. Queuing uses your normal account queue, quota and deduplication. {report.catalogChecked ? 'Treatments below passed the scoped compiler.' : 'Sync this scope and its operators to validate candidates.'}</p>
        <div className="flex flex-wrap gap-2">{methods.slice(0, 2).map((method) => <Checkbox key={method} label={method === 'original' ? 'Original control' : 'Inverse control'} checked={selected.includes(method)} onChange={(e) => setSelected((prior) => e.target.checked ? [...prior, method] : prior.filter((m) => m !== method))} />)}</div>
        {report.catalogChecked && !report.variants.length ? <p className="text-xs text-md">No compatible, distinct candidates.</p> : null}
        <div className="grid items-start gap-2 xl:grid-cols-3">{[...new Set(report.variants.map(({ family }) => family))].map((family) => <Card flat key={family} className="grid min-w-0 gap-2 p-2">
          <h4 className="text-sm font-semibold">{family}</h4>
          {report.variants.filter((variant) => variant.family === family).map((variant) => <div key={variant.method} className="grid min-w-0 gap-1 border-t border-border pt-2">
            <Checkbox label={variant.method} checked={selected.includes(variant.method)} onChange={(e) => setSelected((prior) => e.target.checked ? [...prior, variant.method] : prior.filter((m) => m !== variant.method))} />
            {variant.settings ? <p className="text-xs text-md">{settingChanges(variant.settings, report.settings)}</p> : <code className="truncate text-xs text-md" title={variant.expression}>{variant.expression}</code>}
          </div>)}
        </Card>)}</div>
      </Card> : null}
      {report && page === 'runs' ? <Card flat className="grid gap-2 p-3 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2"><div><h3 className="text-sm font-semibold">Lab runs</h3><p className="text-md">{trials.length} saved · {pending} pending</p></div>
          <div className="flex flex-wrap gap-2"><NativeSelect className="w-auto" aria-label="Filter runs by state" value={runFilter} onChange={(e) => setRunFilter(e.target.value)}><option value="all">All runs</option><option value="active">In progress</option><option value="done">Completed</option><option value="failed">Failed</option></NativeSelect>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void refreshTrials(report.baseline).catch((cause) => setError(errorMessage(cause)))}>Refresh runs</Button></div></div>
        {visibleTrials.map((trial) => {
          const changes = settingChanges({ ...trial.settings }, report.settings);
          return <div key={trial.id} className="grid min-w-0 gap-1 rounded-sm border border-border p-2 md:grid-cols-[minmax(0,1fr)_auto]">
          <div className="grid min-w-0 gap-1">
            <strong>{trial.alphaId ?? trial.id} · {trial.state}</strong>
            <code className="truncate text-md" title={trial.expression}>{trial.expression}</code>
            {changes ? <span className="text-md">{changes}</span> : null}
            <span>Sharpe {number(trial.sharpe)} · Fitness {number(trial.fitness)} · Turnover {percent(trial.turnover)} · Drawdown {percent(trial.drawdown)}</span>
            {trial.error?.message ? <span className="text-md">{trial.error.message}</span> : null}
          </div>
          {trial.alphaId ? <div className="flex flex-wrap items-center gap-1">
            {trial.expression === report.inverseExpression ? <Button size="sm" variant="ghost" onClick={() => { setInverse(trial.alphaId!); setConfirmUnits(false); setPage('study'); }}>Use as inverse</Button> : null}
            <Button size="sm" variant="ghost" onClick={() => setCompareId(trial.alphaId!)}>Compare P&amp;L</Button>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => void fetch(trial.alphaId!)}>Fetch P&amp;L</Button>
            {(trial.sharpe ?? 0) > 0 && (trial.returns ?? 0) > 0 ? <Button size="sm" variant="outline" disabled={busy} onClick={() => void check(trial.alphaId!)}>BRAIN checks</Button> : null}
          </div> : null}
        </div>;
        })}
        {reused.map((row, index) => <div key={index} className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2"><code className="min-w-0 max-w-full truncate" title={row.expression}>{row.expression}</code>{row.reused?.alphaId ? <Button size="sm" variant="outline" onClick={() => setCompareId(row.reused!.alphaId!)}>Compare reused run</Button> : <span>Existing trial pending</span>}</div>)}
        {trials.length > 0 && !visibleTrials.length ? <p>No runs match this status.</p> : null}
        {!trials.length && !reused.length ? <p>No runs queued from this baseline.</p> : null}
      </Card> : null}
      {report ? <>
      {compareId ? <Drawer open title="Compare lab run" onClose={() => setCompareId(undefined)}><ExperimentEvidence compact original={report.baseline} candidate={compareId} /></Drawer> : null}
      {checks ? <Drawer open title="Saved BRAIN submission checks" subtitle={checks.alphaId} onClose={() => setChecks(undefined)}><div className="grid gap-1 text-xs">{checks.rows.map((row) => <p className="border-b border-border pb-1" key={row.name}>{row.name} · {row.result ?? 'pending'} · {number(row.value)} / {number(row.limit)}</p>)}</div><Button className="mt-2" size="sm" variant="outline" onClick={() => { setReviewId(checks.alphaId); setChecks(undefined); }}>Open submission review</Button></Drawer> : null}
      {reviewId ? <Drawer open title="Review CHN submission" onClose={() => setReviewId(undefined)}><SubmitReview alphaId={reviewId} onClose={() => setReviewId(undefined)} /></Drawer> : null}
    </> : null}
    </div>
    {picker ? <Drawer open title="Choose a China baseline" subtitle="Saved regular CHN equity alphas in this account" onClose={() => setPicker(false)}>
      <SavedRunPicker onPick={(id) => { chooseBaseline(id); void inspect('study', id); }} />
    </Drawer> : null}
  </section>;
}
