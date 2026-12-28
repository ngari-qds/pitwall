import { useState } from 'react';
import toast from '../../lib/toast';
import { Badge, Button, Callout, Card, Checkbox, Input, cn } from '@pitwall/ui';
import { FlaskConical, ListTree, Search } from 'lucide-react';
import { api, errorMessage, type FinderRequest, type FoundFields } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { useSimContext } from '../../lib/simContext';
import { sendToLadder } from '../../lib/workbenchDraft';
import { isEnabled } from '../../lib/features';
import { Drawer } from '../../components/Drawer';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { DossierCard } from './DossierCard';

const pct = (v: number | null) => (v == null ? '—' : `${Math.round(v * 100)}%`);

/**
 * The Untapped Fields finder: fields few researchers use (none, for virgin ones) whose coverage
 * and history are good enough to trade on, ranked by what your own record expects of them, spread
 * over datasets and categories, with the other regions that list each. Probe the best (a quick
 * dossier in two simulations) before a ladder spends more.
 */
export function UntappedFields({ onOpenWorkbench }: { onOpenWorkbench?: () => void }) {
  const [settings, setSettings] = useSimContext('REGULAR');
  const [maxUsers, setMaxUsers] = useRemembered('data.untapped.maxUsers', 10);
  const [virgin, setVirgin] = useRemembered('data.untapped.virgin', false);
  const [coverage, setCoverage] = useRemembered('data.untapped.coverage', 0.7);
  const [history, setHistory] = useRemembered('data.untapped.history', 0.8);
  const [minValue, setMinValue] = useRemembered<string>('data.untapped.minValue', '');
  const [vectors, setVectors] = useRemembered('data.untapped.vectors', true);
  const [stratify, setStratify] = useRemembered('data.untapped.stratify', true);
  const [found, setFound] = useState<FoundFields | null>(null);
  const [busy, setBusy] = useState(false);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [probe, setProbe] = useState<string | null>(null);
  const [scopeOpen, setScopeOpen] = useState(false);
  const scopeLabel = settings ? `${settings.instrumentType}·${settings.region}·${settings.delay}·${settings.universe}` : '';

  async function find() {
    if (!settings) return;
    setBusy(true);
    try {
      const req: FinderRequest = { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe, maxUsers: maxUsers < 0 ? null : maxUsers, virginOnly: virgin, minCoverage: coverage, minHistory: history, kinds: vectors ? ['MATRIX', 'VECTOR'] : ['MATRIX'], datasets: [], categories: [], minValueScore: minValue.trim() === '' ? null : Number(minValue), count: 40, stratify };
      const f = await api.untappedFields(req);
      setFound(f);
      setChosen(new Set(f.fields.slice(0, 5).map((x) => x.id)));
    } catch (e) {
      toast.error(errorMessage(e), { id: 'untapped' });
    } finally {
      setBusy(false);
    }
  }

  const leftOut = found ? Object.entries(found.leftOut).sort((a, b) => b[1] - a[1]) : [];
  return (
    <div className="grid h-full min-h-0 grid-rows-[auto_minmax(0,1fr)] gap-3">
      <Card className="flex flex-wrap items-end gap-3 p-3">
        <div className="min-w-0">
          <span className="block text-[10px] font-semibold uppercase tracking-widest text-lo">Scope</span>
          <button type="button" className="ah-focus-ring font-data text-xs text-hi underline-offset-2 hover:underline" onClick={() => setScopeOpen(true)}>{settings ? settingsSummary(settings) : 'Choose the scope'}</button>
        </div>
        <label className="grid gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">At most researchers</span>
          <Input type="number" min={0} className="h-8 w-24 text-xs" value={maxUsers} onChange={(e) => setMaxUsers(Math.max(0, Number(e.target.value) || 0))} aria-label="At most researchers" disabled={virgin} />
        </label>
        <label className="grid gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Coverage ≥</span>
          <Input type="number" min={0} max={1} step={0.05} className="h-8 w-20 text-xs" value={coverage} onChange={(e) => setCoverage(Math.min(1, Math.max(0, Number(e.target.value) || 0)))} aria-label="Coverage at least" />
        </label>
        <label className="grid gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">History ≥</span>
          <Input type="number" min={0} max={1} step={0.05} className="h-8 w-20 text-xs" value={history} onChange={(e) => setHistory(Math.min(1, Math.max(0, Number(e.target.value) || 0)))} aria-label="History at least" />
        </label>
        <label className="grid gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Value ≥</span>
          <Input type="number" step={0.1} className="h-8 w-20 text-xs" placeholder="any" value={minValue} onChange={(e) => setMinValue(e.target.value)} aria-label="Dataset value score at least" title="The least value score of the field's dataset" />
        </label>
        <Checkbox checked={virgin} onChange={(e) => setVirgin(e.target.checked)} label="Virgin only (no alpha uses it)" />
        <Checkbox checked={vectors} onChange={(e) => setVectors(e.target.checked)} label="Vector fields too" />
        <Checkbox checked={stratify} onChange={(e) => setStratify(e.target.checked)} label="Spread over datasets" />
        <Button size="sm" className="ml-auto" loading={busy} disabled={!settings} onClick={find}>
          <Search className="h-3.5 w-3.5" aria-hidden="true" /> Find fields
        </Button>
      </Card>
      <div className="grid min-h-0 grid-rows-[minmax(0,1fr)] gap-3 xl:grid-cols-[minmax(0,3fr)_minmax(280px,1fr)]">
        <Card className="flex min-h-0 flex-col gap-2 p-3">
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            <span className="text-[11px] font-semibold uppercase tracking-widest text-hi">Untapped fields</span>
            {found ? <span className="text-[11px] text-lo">{found.fields.length} shown of {found.eligible} eligible, from {found.considered} in {found.scope}{found.recordAlphas ? ` · ranked by your record (${found.recordAlphas} alphas)` : ''}</span> : null}
            <span className="ml-auto flex gap-2">
              {isEnabled('ladder') ? (
                <Button size="sm" variant="outline" disabled={!chosen.size} onClick={() => { sendToLadder([...chosen], settings ?? undefined); onOpenWorkbench?.(); }} title="Every operator on these fields, in the Workbench's Operator Ladder">
                  <ListTree className="h-3.5 w-3.5" aria-hidden="true" /> Ladder {chosen.size || ''}
                </Button>
              ) : null}
            </span>
          </div>
          {found?.notes.map((n) => <Callout key={n} tone="gold" className="shrink-0 text-xs">{n}</Callout>)}
          <div className="min-h-0 flex-1 overflow-y-auto border border-border">
            {found?.fields.length ? (
              <table className="w-full table-fixed text-[11px]">
                <thead className="sticky top-0 bg-s2 text-left text-lo">
                  <tr>
                    <th className="w-7 px-2 py-1" />
                    <th className="px-2 py-1 font-normal">Field</th>
                    <th className="w-16 px-2 py-1 text-right font-normal">Expected</th>
                    <th className="w-12 px-2 py-1 text-right font-normal">Users</th>
                    <th className="w-16 px-2 py-1 text-right font-normal">Coverage</th>
                    <th className="w-14 px-2 py-1 text-right font-normal">History</th>
                    <th className="w-12 px-2 py-1 text-right font-normal" title="BRAIN's value score of the field's dataset">Value</th>
                    <th className="w-20 px-2 py-1 font-normal">Also in</th>
                    <th className="w-10 px-2 py-1" />
                  </tr>
                </thead>
                <tbody>
                  {found.fields.map((f) => (
                    <tr key={f.id} className={cn('border-t border-border align-top', probe === f.id && 'bg-accent/5')}>
                      <td className="px-2 py-1"><input type="checkbox" checked={chosen.has(f.id)} onChange={() => setChosen((s) => { const n = new Set(s); if (n.has(f.id)) n.delete(f.id); else n.add(f.id); return n; })} aria-label={`Choose ${f.id}`} /></td>
                      <td className="px-2 py-1">
                        <span className="block truncate font-data text-hi" title={f.id}>{f.id} {f.kind !== 'MATRIX' ? <Badge variant="neutral">{f.kind.toLowerCase()}</Badge> : null}</span>
                        <span className="block truncate text-lo" title={`${f.description ?? ''}\n${f.why.join(' · ')}`}>{f.datasetId ?? '—'} · {f.category ?? '—'}{f.description ? ` · ${f.description}` : ''}</span>
                      </td>
                      <td className="px-2 py-1 text-right font-data" title={f.why.join('\n')}>{f.expected.toFixed(2)}</td>
                      <td className="px-2 py-1 text-right font-data">{f.users ?? '—'}</td>
                      <td className="px-2 py-1 text-right font-data">{pct(f.coverage)}</td>
                      <td className="px-2 py-1 text-right font-data">{pct(f.history)}</td>
                      <td className="px-2 py-1 text-right font-data">{f.valueScore != null ? f.valueScore.toFixed(1) : '—'}</td>
                      <td className="truncate px-2 py-1 font-data text-lo" title={f.regions.join(', ')}>{f.regions.length ? f.regions.join(', ') : '—'}</td>
                      <td className="px-2 py-1 text-right"><Button size="sm" variant="ghost" onClick={() => setProbe(f.id)} title="Its dossier: what the catalog says, and a quick probe in two simulations"><FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /></Button></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="p-3 text-xs text-lo">{found ? 'No field passes these filters: allow more researchers, or lower the coverage or history floor.' : 'Find fields few researchers use whose coverage and history are good, ranked by what your own submitted alphas say holds up in this market. Bookkeeping fields (ids, timestamps, update flags) are left out.'}</p>
            )}
          </div>
        </Card>
        <Card className="flex min-h-0 flex-col gap-2 overflow-y-auto p-3">
          {probe && scopeLabel ? (
            <DossierCard field={probe} scope={scopeLabel} onClose={() => setProbe(null)} />
          ) : (
            <>
              <span className="text-[11px] font-semibold uppercase tracking-widest text-hi">Left out</span>
              {leftOut.length ? (
                <ul className="grid gap-1 text-[11px]">
                  {leftOut.map(([why, n]) => <li key={why} className="flex justify-between gap-2"><span className="text-mid">{why}</span><span className="font-data text-lo">{n}</span></li>)}
                </ul>
              ) : <p className="text-[11px] text-lo">What the filters leave out is counted here.</p>}
              <p className="mt-auto text-[11px] text-lo">Expected quality: your record's score for the dataset (else its category), plus a crowding bonus that fades with researchers, and coverage and history above their floors. Probe a field for its dossier before the ladder spends more.</p>
            </>
          )}
        </Card>
      </div>
      <Drawer open={scopeOpen} title="Scope" subtitle="The catalog the finder reads" onClose={() => setScopeOpen(false)}>
        <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
      </Drawer>
    </div>
  );
}
