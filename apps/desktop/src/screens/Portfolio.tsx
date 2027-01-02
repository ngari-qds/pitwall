import { ScreenJobs } from '../components/ScreenJobs';
import { useCallback, useEffect, useState } from 'react';
import { useDestination } from '../lib/useDestination';
import { Badge, EmptyState, PageHeader, Select, Tabs } from '@pitwall/ui';
import { Activity, FlaskConical, Grid3x3, LineChart, ListChecks, Network, Scale, Trophy, Waves } from 'lucide-react';
import toast from '../lib/toast';
import { api, errorMessage, type OsmosisOptions, type OsmosisPlan, type OsmosisScope } from '../ipc';
import { DEFAULT_OSMOSIS_OPTIONS } from '../ipc/previewOsmosis';
import { useRemembered } from '../lib/useRemembered';
import { Plans } from './portfolio/Plans';
import { ComboLabTab } from './portfolio/ComboLabTab';
import { ControlTab } from './portfolio/ControlTab';
import { CompetitionsTab } from './portfolio/CompetitionsTab';
import { OsmosisFlow } from './portfolio/OsmosisFlow';
import { PoolMapTab } from './portfolio/PoolMapTab';
import { FrontierTab } from './portfolio/FrontierTab';
import { PowerPoolTab } from './portfolio/PowerPoolTab';
import { PyramidsTab } from './portfolio/PyramidsTab';
import { PortfolioRefresh } from './portfolio/Refresh';
import { ScreenGuide } from '../components/ScreenGuide';
import { useScreenActive } from '../lib/screenActive';

type Tab = 'pyramids' | 'osmosis' | 'frontier' | 'powerpool' | 'plans' | 'map' | 'combo' | 'control' | 'competitions';
const TABS: Tab[] = ['pyramids', 'osmosis', 'frontier', 'powerpool', 'plans', 'map', 'combo', 'control', 'competitions'];

const short = (label: string) => label.replace('EQUITY·', '').replace(/·(\d)$/, ' · D$1');

/**
 * Portfolio: your pool as a whole. Pyramids and Genius come first (what is active this quarter and
 * where to aim next); then Osmosis in four steps (how many alphas, the method with the two-year
 * optimiser as the main one, clear the scope's points, allocate), the efficient frontier, the Power
 * Pool picker, the saved plans, the pool map of correlated alphas and the combo lab.
 */
export function Portfolio() {
  const [stored, setTab] = useRemembered<Tab>('portfolio.tab', 'pyramids');
  const [destination] = useDestination('portfolio');
  useEffect(() => {
    if (destination?.id === 'families') setTab('map');
    if (destination?.id === 'competitions') setTab('competitions');
  }, [destination, setTab]);
  const tab: Tab = TABS.includes(stored) ? stored : 'pyramids';
  const [scopes, setScopes] = useState<OsmosisScope[] | null>(null);
  const [scopeLabel, setScopeLabel] = useRemembered<string>('portfolio.scope', '');
  const [options, setOptions] = useState<OsmosisOptions>({ ...DEFAULT_OSMOSIS_OPTIONS, novemberReview: true });
  const [plans, setPlans] = useState<OsmosisPlan[]>([]);
  // Bumped by Refresh: every tab reads again.
  const [version, setVersion] = useState(0);

  const loadPlans = useCallback(() => api.osmosisPlans().then(setPlans).catch((e) => toast.error(errorMessage(e))), []);
  const loadScopes = useCallback(() => {
    api
      .osmosisScopes()
      .then(setScopes)
      .catch((e) => toast.error(errorMessage(e)));
  }, []);
  // Read again each time Portfolio shows (allocations and alphas change elsewhere).
  const screenActive = useScreenActive();
  useEffect(() => {
    if (!screenActive) return;
    loadScopes();
    loadPlans();
  }, [loadScopes, loadPlans, screenActive]);

  const scope = scopes?.find((s) => s.label === scopeLabel) ?? scopes?.[0] ?? null;
  const drafts = plans.filter((p) => p.status === 'draft').length;
  const needsScope = tab === 'map' || tab === 'combo';
  const noAlphas = scopes != null && scopes.length === 0;
  const evidenceScopes = scope && (needsScope || tab === 'frontier') ? [scope] : scopes ?? [];
  const live = evidenceScopes.reduce((n, s) => n + s.alphas, 0);
  const measured = evidenceScopes.reduce((n, s) => n + s.withPnl, 0);
  const changed = () => {
    loadPlans();
    loadScopes();
  };
  const refreshed = () => {
    changed();
    setVersion((v) => v + 1);
  };

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader
        title="Portfolio"
        subtitle={tab === 'competitions' ? 'Alpha and prompt competitions on BRAIN' : 'Pyramids, Genius, allocations, and the live alpha book'}
        actions={tab === 'competitions' ? undefined : (
          <div className="flex items-center gap-2">
            {needsScope && scopes?.length ? (
              <Select<string> label="Region and delay" required value={scope?.label ?? ''} onChange={setScopeLabel} options={scopes.map((s) => ({ value: s.label, label: short(s.label), description: `${s.alphas} live` }))} className="h-9 w-44 py-1" />
            ) : null}
            <ScreenJobs screen="portfolio" /><PortfolioRefresh onDone={refreshed} />
          </div>
        )}
      />
      {tab !== 'competitions' ? <ScreenGuide id="portfolio" needs={['alphas', 'pnl']} steps={['Pyramids: what is active this quarter and where to aim', 'Osmosis: review and apply an allocation', 'Plans, the pool map, the combo lab, and process control on every live alpha']} /> : null}
      <Tabs<Tab>
        value={tab}
        onChange={setTab}
        className="shrink-0"
        tabs={[
          { value: 'pyramids', label: 'Pyramids & Genius', icon: Grid3x3 },
          { value: 'competitions', label: 'Competitions', icon: Trophy },
          { value: 'osmosis', label: 'Osmosis', icon: Scale },
          { value: 'frontier', label: 'Frontier', icon: LineChart },
          { value: 'powerpool', label: 'Power Pool', icon: Waves },
          { value: 'plans', label: 'Plans', icon: ListChecks, badge: drafts ? <Badge variant="accent">{drafts}</Badge> : undefined },
          { value: 'map', label: 'Pool map', icon: Network },
          { value: 'combo', label: 'Combo lab', icon: FlaskConical },
          { value: 'control', label: 'Process control', icon: Activity },
        ]}
      />
      {live > 0 && (['osmosis', 'frontier', 'powerpool', 'map', 'combo', 'control'] as Tab[]).includes(tab) ? (
        <p className="shrink-0 text-xs text-lo">Daily PnL coverage {measured.toLocaleString()} of {live.toLocaleString()} live alphas{evidenceScopes.length === 1 ? ` · ${short(evidenceScopes[0].label)}` : ' · all synced scopes'}.{measured < live ? ' Missing series leave correlation unmeasured.' : ''}</p>
      ) : null}
      <div className="min-h-0 flex-1">
        {tab === 'pyramids' ? <PyramidsTab version={version} /> : null}
        {tab === 'competitions' ? <CompetitionsTab version={version} /> : null}
        {tab !== 'pyramids' && tab !== 'competitions' && noAlphas ? (
          <EmptyState title="No live submitted alphas yet" body="Fetch your submitted alphas on the Data screen (the default fetch brings live ones with their daily PnL); Osmosis allocates across them per region and delay." />
        ) : null}
        {tab === 'frontier' && scopes?.length ? <FrontierTab scope={scope} /> : null}
        {tab === 'powerpool' ? <PowerPoolTab scope={scope} /> : null}
        {tab === 'osmosis' && scopes?.length ? <OsmosisFlow scopes={scopes} scope={scope} onScope={(s) => setScopeLabel(s.label)} options={options} onOptions={setOptions} onChanged={changed} /> : null}
        {tab === 'plans' ? (
          <div className="h-full overflow-y-auto">
            <Plans plans={plans} onChanged={changed} />
          </div>
        ) : null}
        {tab === 'map' && scope ? (
          <div className="h-full overflow-y-auto">
            <PoolMapTab key={version} region={scope.scope.region} delay={scope.scope.delay} />
          </div>
        ) : null}
        {tab === 'control' ? <ControlTab version={version} /> : null}
        {tab === 'combo' && scope ? (
          <div className="h-full overflow-y-auto">
            <ComboLabTab key={version} region={scope.scope.region} delay={scope.scope.delay} />
          </div>
        ) : null}
      </div>
    </div>
  );
}
