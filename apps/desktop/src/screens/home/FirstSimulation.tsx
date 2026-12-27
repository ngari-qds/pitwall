import { useEffect, useState } from 'react';
import { Badge, Button, cn } from '@pitwall/ui';
import { FlaskConical, Play } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type ManualTrial, type Preflight } from '../../ipc';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { useSimContext } from '../../lib/simContext';
import { Explain } from '../../components/Explain';
import { useScreenActive } from '../../lib/screenActive';

/** Three classic first ideas on price data every region has, each with what it bets on. */
const EXAMPLES = [
  { expression: 'rank(-ts_delta(close, 5))', idea: 'Short-term reversal: the stocks that rose most over a week tend to give part of it back.' },
  { expression: '-ts_rank(returns, 21)', idea: 'Momentum fades: a stock at the top of its own month of returns is sold, one at the bottom bought.' },
  { expression: 'rank(-ts_corr(close, volume, 10))', idea: 'Price and volume moving apart: when rising prices come on falling volume, the move is weak.' },
];

const DONE = ['done', 'failed', 'cancelled'];

const two = (v: number | null) => (v === null || !Number.isFinite(v) ? '—' : v.toFixed(2));
const pct = (v: number | null) => (v === null || !Number.isFinite(v) ? '—' : `${(v * 100).toFixed(1)}%`);

/**
 * The first simulation, guided: an example expression explained, the settings it runs with in
 * words, the checks every simulation passes first, one simulation, then what the result says and
 * what to try next. It is an ordinary simulation: the Queue and the Workbench show it too.
 */
export function FirstSimulation() {
  const screenActive = useScreenActive();
  const [settings, setSettings] = useSimContext('REGULAR');
  const [pick, setPick] = useState(0);
  const [preflight, setPreflight] = useState<Preflight | null>(null);
  const [trialId, setTrialId] = useState<string | null>(null);
  const [trial, setTrial] = useState<ManualTrial | null>(null);
  const [busy, setBusy] = useState(false);
  // The settings come from what this account may use: fetched here when it is not yet.
  const [access, setAccess] = useState<boolean | null>(null);
  const [fetching, setFetching] = useState(false);
  const example = EXAMPLES[pick];

  useEffect(() => {
    if (access || !screenActive) return;
    let live = true;
    const look = () =>
      api
        .dataOverview()
        .then((d) => live && setAccess(!!d.accessFetchedAt))
        .catch(() => live && setAccess(false));
    look();
    if (!fetching) return () => void (live = false);
    const id = setInterval(look, 2500);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [access, fetching, screenActive]);

  async function fetchAccess() {
    setFetching(true);
    try {
      await api.syncQueue({ job: 'access' });
    } catch (e) {
      toast.error(errorMessage(e));
      setFetching(false);
    }
  }

  useEffect(() => {
    if (!settings) return;
    let live = true;
    setPreflight(null);
    api
      .simPreflight({ expression: example.expression, settings })
      .then((p) => live && setPreflight(p))
      .catch(() => live && setPreflight(null));
    return () => {
      live = false;
    };
  }, [example.expression, settings]);

  // Follows the simulation until BRAIN is done with it.
  useEffect(() => {
    if (!trialId || !screenActive || (trial && DONE.includes(trial.state))) return;
    let live = true;
    const look = () =>
      api
        .queueTrials('workbench', 50)
        .then((ts) => {
          const t = ts.find((x) => x.id === trialId);
          if (live && t) setTrial(t);
        })
        .catch(() => undefined);
    look();
    const id = setInterval(look, 3000);
    return () => {
      live = false;
      clearInterval(id);
    };
  }, [trialId, trial, screenActive]);

  async function simulate() {
    if (!settings) return;
    setBusy(true);
    try {
      const [q] = await api.simQueue([{ expression: example.expression, settings, label: 'first simulation' }], false);
      if (q?.error) throw { kind: 'invalid', message: q.error };
      if (q?.reused) toast('Simulated before: its result is shown again, nothing was spent');
      setTrial(null);
      setTrialId(q?.trialId ?? null);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const duplicate = preflight?.duplicate ?? null;
  const done = trial?.state === 'done';
  const good = done && (trial?.sharpe ?? 0) >= 1.25 && (trial?.fitness ?? 0) >= 1;

  return (
    <div className="grid gap-3">
      {/* The form loads the account's settings even while it is not shown. */}
      {access ? (
        <div hidden>
          <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
        </div>
      ) : null}
      {access === false ? (
        <div className="flex w-full flex-wrap items-center justify-between gap-2 border border-dashed border-border-hi px-3 py-2">
          <span className="text-xs text-md">First, what this account may use (its regions, universes and settings): one API call, never a simulation.</span>
          <Button size="sm" variant="accent" loading={fetching} onClick={fetchAccess}>
            Fetch it
          </Button>
        </div>
      ) : null}
      <ol className="grid w-full grid-cols-1 gap-3 text-sm xl:grid-cols-2 text-md">
        <li className="grid gap-1.5">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">1 · The expression: how much to hold of each stock, every day</span>
          <div className="flex flex-wrap gap-1.5">
            {EXAMPLES.map((x, i) => (
              <button
                key={x.expression}
                type="button"
                aria-pressed={pick === i}
                disabled={!!trialId && !DONE.includes(trial?.state ?? '')}
                onClick={() => {
                  setPick(i);
                  setTrialId(null);
                  setTrial(null);
                }}
                className={cn('ah-focus-ring border px-2 py-1 font-data text-xs', pick === i ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
              >
                {x.expression}
              </button>
            ))}
          </div>
          <p className="text-xs">{example.idea} Positive values are bought, negative sold; rank spreads them evenly between the two.</p>
        </li>
        <li className="grid gap-1">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">2 · The settings: where and how it trades</span>
          <p className="text-xs">
            <span className="font-data text-hi">{settingsSummary(settings)}</span>. The universe is the stocks it may hold; neutralization keeps it balanced within each group, so it bets on the stocks, not the market; decay smooths the positions over days. Change them in the Workbench later.
          </p>
        </li>
        <li className="grid gap-1.5">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">3 · Checked first, then one simulation</span>
          <div className="flex flex-wrap items-center gap-2 text-xs">
            {preflight ? (
              <>
                <Badge variant={preflight.simulatable ? 'success' : 'danger'}>{preflight.simulatable ? 'compiles here' : 'does not compile'}</Badge>
                {preflight.structure ? <Badge variant="neutral">{preflight.structure}</Badge> : null}
                <Badge variant={duplicate ? 'gold' : 'accent'}>{duplicate ? 'simulated before: no cost' : `${preflight.cost} simulation`}</Badge>
              </>
            ) : (
              <span className="text-lo">{settings ? 'checking…' : access === false ? 'needs what this account may use (above)' : 'loading your settings…'}</span>
            )}
            <Button size="sm" variant="accent" loading={busy} disabled={!settings || !preflight?.simulatable || (!!trialId && !DONE.includes(trial?.state ?? ''))} onClick={simulate}>
              <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate it
            </Button>
          </div>
          <p className="text-xs">Every simulation is checked like this before BRAIN sees it: the operators and fields exist here, the settings are ones this account may use, and it was never simulated before.</p>
        </li>
        {trialId ? (
          <li className="grid gap-1.5">
            <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">4 · What the result says</span>
            {!trial || !DONE.includes(trial.state) ? (
              <p className="flex items-center gap-2 text-xs">
                <FlaskConical className="h-3.5 w-3.5 animate-pulse text-accent-ink" aria-hidden="true" /> {trial ? `${trial.state} with BRAIN…` : 'sent to BRAIN…'} A simulation takes about a minute.
              </p>
            ) : trial.state !== 'done' ? (
              <p className="text-xs text-danger-ink">{trial.error?.message ?? `The simulation ${trial.state}.`}</p>
            ) : (
              <>
                <p className="font-data text-xs text-hi">
                  Sharpe {two(trial.sharpe)} · fitness {two(trial.fitness)} · turnover {pct(trial.turnover)} · returns {pct(trial.returns)}
                </p>
                <p className="text-xs">
                  {good
                    ? 'Sharpe at least 1.25 and fitness at least 1: the usual floor for submitting. Before you do, Robustness on the Alphas screen tests whether it is a real effect or a lucky setting.'
                    : 'Most first ideas fall short of the usual floor (Sharpe 1.25, fitness 1): that is normal. Explain says why and what to change; Invent and Mission Control try many variations for you.'}
                </p>
                {trial.alphaId ? <Explain alphaId={trial.alphaId} /> : null}
              </>
            )}
          </li>
        ) : null}
      </ol>
    </div>
  );
}
