import { useState } from 'react';
import { Button, Card, Textarea } from '@pitwall/ui';
import { Compass, Rocket, Sparkles } from 'lucide-react';
import type { MissionDetail } from '../../ipc';
import { runBestDirection } from '../../lib/bestDirection';

const EXAMPLES = [
  'gbr d1 analyst, single dataset',
  'Low-turnover fundamental alphas in EUR, single field and single dataset, 300 sims',
  'USA analyst and news, cross-dataset with at most two categories',
  'Power Pool style: single dataset alphas with simple operators in ASI',
  'SuperAlphas from my USA alphas, 30 sims',
];

/** "Tell Pitwall what you want" — or let it recommend. */
export function Brief({ crew, busy, onPlan, onStarted }: { crew: string; busy: boolean; onPlan: (intent: string) => void; onStarted?: (d: MissionDetail) => void }) {
  const [intent, setIntent] = useState('');
  const [running, setRunning] = useState(false);
  const ai = !crew.startsWith('rules');
  return (
    <Card className="p-4" glow="accent">
      <h3 className="font-display text-lg font-bold uppercase tracking-wide text-hi">What should Pitwall work on?</h3>
      <p className="mt-0.5 font-body text-[10px] uppercase tracking-widest text-lo">
        {ai ? 'The Strategist plans it; you review it before anything runs' : 'The recommender plans it, no AI needed; you review it before anything runs'}
      </p>
      <p className="mt-1 text-[11px] text-lo">Read in any letter case: region (gbr, usa…), delay (d0, d1), universe, data category (analyst, fundamental…), and direction (single field, single dataset, cross dataset), turnover, simulations.</p>
      <form
        className="mt-3 grid gap-2.5"
        onSubmit={(e) => {
          e.preventDefault();
          if (intent.trim()) onPlan(intent);
        }}
      >
        <Textarea
          rows={3}
          value={intent}
          onChange={(e) => setIntent(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && intent.trim()) onPlan(intent);
          }}
          placeholder="Your own words: regions, data categories, structure, turnover, how many simulations… or SuperAlphas from your alphas"
          aria-label="What you want"
        />
        <details className="text-xs text-lo">
          <summary className="ah-focus-ring cursor-pointer select-none">Examples</summary>
          <div className="mt-1.5 grid gap-1">
            {EXAMPLES.map((x) => (
              <button key={x} type="button" className="border border-border px-2 py-1 text-left text-[11px] text-md hover:border-accent hover:text-hi" onClick={() => setIntent(x)}>
                {x}
              </button>
            ))}
          </div>
        </details>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="submit" size="sm" variant="accent" loading={busy} disabled={!intent.trim()}>
            <Sparkles className="h-4 w-4" aria-hidden="true" /> Plan it
          </Button>
          <Button size="sm" variant="outline" disabled={busy} onClick={() => onPlan('')} title="Pitwall picks under-covered pyramids and less crowded data">
            <Compass className="h-4 w-4" aria-hidden="true" /> Recommend for me
          </Button>
          <Button
            size="sm"
            variant="accent"
            disabled={busy || running}
            loading={running}
            onClick={async () => {
              setRunning(true);
              const d = await runBestDirection();
              setRunning(false);
              if (d) onStarted?.(d);
            }}
            title="Recommend and start at once: the pyramid a submission away first, then untouched ones (multipliers counted), on the least crowded data — within each campaign's simulation budget"
          >
            <Rocket className="h-4 w-4" aria-hidden="true" /> Best direction now
          </Button>
        </div>
        <span className="text-[11px] text-lo">Recommend and Plan wait for you to press Start; Best direction now starts the recommendation at once.</span>
      </form>
    </Card>
  );
}
