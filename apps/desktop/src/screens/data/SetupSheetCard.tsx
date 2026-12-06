import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Panel, Skeleton, cn } from '@pitwall/ui';
import { FlaskConical, Wand2 } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type Basis, type SetupSheet } from '../../ipc';
import { useScreenActive } from '../../lib/screenActive';

export const BASIS_TONE: Record<Basis, 'danger' | 'neutral' | 'accent' | 'gold' | 'success'> = {
  RULE: 'danger',
  PRIOR: 'neutral',
  DATA: 'accent',
  YOURS: 'gold',
  TESTED: 'success',
};

const BASIS_HELP: Record<Basis, string> = {
  RULE: 'A hard rule: never overridden',
  PRIOR: "BRAIN's documented guidance",
  DATA: "The data's measured properties",
  YOURS: 'Your own out-of-sample history',
  TESTED: 'The pre-registered experiment',
};

/** Settings the sheet can put in a settings form. */
export const APPLIABLE = ['universe', 'neutralization', 'decay', 'truncation', 'nanHandling', 'pasteurization', 'unitHandling', 'maxTrade', 'delay'];

/** The settings a sheet recommends, as a partial settings object. */
export function sheetSettings(sheet: SetupSheet): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const r of sheet.rows) if (APPLIABLE.includes(r.setting) && r.apply != null) out[r.setting] = r.apply;
  return out;
}

const WB_SHEET = 'pw.workbench.sheet';

/** Puts a sheet's settings in the Workbench's regular-alpha settings, and opens the Workbench. */
export function applyInWorkbench(sheet: SetupSheet) {
  try {
    window.localStorage.setItem(WB_SHEET, JSON.stringify(sheetSettings(sheet)));
  } catch {
    // Storage blocked: the event still carries nothing; the Workbench keeps its settings.
  }
  window.dispatchEvent(new CustomEvent('pw:workbench-sheet'));
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
}

/** Reads (and clears) settings another screen left for the Workbench. */
export function takeWorkbenchSheet(): Record<string, unknown> | null {
  try {
    const raw = window.localStorage.getItem(WB_SHEET);
    window.localStorage.removeItem(WB_SHEET);
    return raw ? (JSON.parse(raw) as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/**
 * The Setup Sheet: each setting with its basis chips, confidence and one-line reason; what not to
 * tune; the region's rules and notes; and the optional experiment with its cost and fixed rule.
 * `onApply` puts the recommended settings in a form (the Workbench passes its own).
 */
export function SetupSheetCard({ dataset, scope, onApply, compact = false }: { dataset: string; scope: string; onApply?: (settings: Record<string, unknown>) => void; compact?: boolean }) {
  const screenActive = useScreenActive();
  const [sheet, setSheet] = useState<SetupSheet | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    api
      .setupSheet(dataset, scope)
      .then((s) => {
        setSheet(s);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, [dataset, scope]);
  useEffect(load, [load]);
  const running = !!sheet?.experiment?.cells.some((c) => c.state === 'queued' || c.state === 'running' || c.state === 'sent');
  useEffect(() => {
    if (!screenActive) return;
    if (!running) return;
    const id = setInterval(load, 2000);
    return () => clearInterval(id);
  }, [running, load, screenActive]);

  async function run() {
    setBusy(true);
    try {
      setSheet(await api.advisorRun(dataset, scope));
      toast.success('The experiment is queued; it runs once and decides by the rule shown');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  if (error) return <Callout tone="gold">{error}</Callout>;
  if (!sheet) return <Skeleton className="h-48" />;
  const e = sheet.experiment;
  const rows = compact ? sheet.rows.filter((r) => APPLIABLE.includes(r.setting) || r.setting === 'backfill' || r.setting === 'windows') : sheet.rows;
  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">
          {sheet.name ?? sheet.dataset} · {sheet.category ?? 'other'} · {sheet.scope.replace('EQUITY·', '')}
        </p>
        <Button size="sm" variant="accent" onClick={() => (onApply ? onApply(sheetSettings(sheet)) : applyInWorkbench(sheet))}>
          <Wand2 className="h-3.5 w-3.5" aria-hidden="true" /> {onApply ? 'Apply these settings' : 'Use in the Workbench'}
        </Button>
      </div>
      <ul className="grid gap-2 md:grid-cols-2">
        {rows.map((r) => (
          <li key={r.setting + r.label} className="grid gap-1 border border-border p-3">
            <span className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-semibold uppercase tracking-widest text-lo">{r.label}</span>
              <span className="flex flex-wrap gap-1">
                {r.basis.map((b) => (
                  <Badge key={b} variant={BASIS_TONE[b]} title={BASIS_HELP[b]}>
                    {b}
                  </Badge>
                ))}
                <Badge variant="neutral" title="High: rules, data and a test agree. Medium: two agree. Low: a prior alone.">
                  {r.confidence}
                </Badge>
              </span>
            </span>
            <span className="break-all font-data text-sm text-hi">{r.value}</span>
            <span className="text-xs text-md">{r.reason}</span>
            {r.alternatives.length ? <span className="text-[11px] text-lo">Also: {r.alternatives.join(', ')}</span> : null}
          </li>
        ))}
      </ul>
      {sheet.dontTune.length ? (
        <p className="text-xs text-md">
          <span className="font-semibold text-hi">Don't tune:</span> {sheet.dontTune.join('; ')}. Searching these only adds trials.
        </p>
      ) : null}
      {!compact && (sheet.rules.length || sheet.notes.length || sheet.yours.length) ? (
        <ul className="grid gap-1 text-xs text-md">
          {sheet.rules.map((r) => (
            <li key={r}>
              <Badge variant="danger">RULE</Badge> {r}
            </li>
          ))}
          {sheet.notes.map((n) => (
            <li key={n}>· {n}</li>
          ))}
          {sheet.yours.map((y) => (
            <li key={y} className="text-gold-ink">
              · {y}
            </li>
          ))}
        </ul>
      ) : null}
      {e ? (
        <Panel id={`sheet.experiment${compact ? '.wb' : ''}`} flat title="Experiment" summary={e.decision ? `decided: ${e.decision.choice}` : e.cost ? `${e.cost} simulations to run, once` : 'running'} defaultOpen={!compact}>
          <div className="grid gap-3">
            <p className="text-xs text-md">
              Two base signals on <span className="font-data text-hi">{e.field}</span> under {e.neutralizations.join(', ')} in {e.universe}. {e.rule}
            </p>
            <div className="border border-border">
              <table className="w-full table-fixed border-collapse text-xs">
                <thead className="bg-s2">
                  <tr>
                    <th className="border-b border-border px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Neutralization</th>
                    <th className="w-24 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Level</th>
                    <th className="w-24 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Change</th>
                  </tr>
                </thead>
                <tbody>
                  {e.neutralizations.map((n) => (
                    <tr key={n} className={cn('border-b border-border last:border-0', e.decision?.choice === n && 'bg-accent/5')}>
                      <td className="px-3 py-1.5 font-data text-hi">
                        {n}
                        {n === e.prior ? <span className="ml-1 text-[10px] text-lo">prior</span> : null}
                      </td>
                      {(['level', 'change'] as const).map((sg) => {
                        const c = e.cells.find((x) => x.neutralization === n && x.signal === sg);
                        return (
                          <td key={sg} className="px-2 py-1.5 text-right font-data text-md" title={c?.expression}>
                            {c?.sharpe != null ? c.sharpe.toFixed(2) : (c?.state ?? 'not run')}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {e.decision ? (
              <Callout tone={e.decision.moved ? 'accent' : 'success'}>
                {e.decision.reason} <span className="text-[11px] opacity-80">Standard error: {e.decision.errorBasis}.</span>
              </Callout>
            ) : (
              <div className="flex flex-wrap items-center gap-2">
                <Button size="sm" variant="outline" loading={busy} disabled={!e.cost || running} onClick={run}>
                  <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Run the experiment ({e.cost} sims)
                </Button>
                <span className="text-[11px] text-lo">{running ? 'running…' : 'Advisor trials: they never count toward an alpha’s deflated Sharpe.'}</span>
              </div>
            )}
          </div>
        </Panel>
      ) : null}
    </div>
  );
}
