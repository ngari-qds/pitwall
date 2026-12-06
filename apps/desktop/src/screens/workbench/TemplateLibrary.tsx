import { useMemo, useState } from 'react';
import { Badge, Checkbox, Input, cn } from '@pitwall/ui';
import { Search } from 'lucide-react';
import type { TemplateOrigin, TemplateView } from '../../ipc';

export const ORIGIN_LABEL: Record<TemplateOrigin, string> = { builtin: 'built in', yours: 'yours', learned: 'learned' };
export const ORIGIN_TONE: Record<TemplateOrigin, 'neutral' | 'accent' | 'gold'> = { builtin: 'neutral', yours: 'accent', learned: 'gold' };
export const STRUCTURE_SHORT: Record<string, string> = { singleField: 'one field', singleDataset: 'one dataset', crossDataset: 'two datasets' };

type Filter = 'all' | TemplateOrigin;

/** Template text with its slots picked out. */
export function TemplateText({ text, className }: { text: string; className?: string }) {
  const parts = text.split(/(\{[a-z0-9_]+\})/gi);
  return (
    <code className={cn('block break-all font-data text-xs leading-relaxed text-hi', className)}>
      {parts.map((p, i) => (/^\{[a-z0-9_]+\}$/i.test(p) ? <span key={i} className="bg-accent/10 px-0.5 text-accent-ink">{p}</span> : <span key={i}>{p}</span>))}
    </code>
  );
}

/**
 * The library: every template with its record, most promising first. Filter by where it came
 * from, search by name or text, tick templates to run them together as a campaign.
 */
export function TemplateLibrary({ lib, selected, onSelect, picked, onPick }: { lib: TemplateView[]; selected: string | null; onSelect: (id: string) => void; picked: string[]; onPick: (id: string, on: boolean) => void }) {
  const [filter, setFilter] = useState<Filter>('all');
  const [query, setQuery] = useState('');
  const counts = useMemo(() => {
    const c: Record<Filter, number> = { all: lib.length, builtin: 0, yours: 0, learned: 0 };
    for (const t of lib) c[t.template.origin ?? 'builtin'] += 1;
    return c;
  }, [lib]);
  const q = query.trim().toLowerCase();
  const shown = lib.filter((t) => (filter === 'all' || (t.template.origin ?? 'builtin') === filter) && (!q || `${t.template.name} ${t.template.template}`.toLowerCase().includes(q)));
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 flex-wrap gap-1" role="radiogroup" aria-label="Where templates came from">
        {/* "Built in" only where an older version's built-ins you used are still kept. */}
        {(['all', 'builtin', 'yours', 'learned'] as Filter[]).filter((f) => f !== 'builtin' || counts.builtin > 0).map((f) => (
          <button key={f} type="button" role="radio" aria-checked={filter === f} onClick={() => setFilter(f)} className={cn('ah-focus-ring border px-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest', filter === f ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-lo hover:border-border-hi')}>
            {f === 'all' ? 'All' : ORIGIN_LABEL[f]} {counts[f]}
          </button>
        ))}
      </div>
      <div className="relative shrink-0">
        <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-lo" aria-hidden="true" />
        <Input className="pl-9" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search templates" aria-label="Search templates" />
      </div>
      <ul className="grid min-h-0 flex-1 content-start gap-2 overflow-y-auto pr-1">
        {shown.map((t) => {
          const s = t.stats;
          const origin = t.template.origin ?? 'builtin';
          return (
            <li key={t.template.id} className={cn('border p-3', selected === t.template.id ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi', !t.template.enabled && 'opacity-60')}>
              <button type="button" className="ah-focus-ring grid w-full gap-1.5 text-left" onClick={() => onSelect(t.template.id)}>
                <span className="flex items-start justify-between gap-2">
                  <span className="text-sm text-hi">{t.template.name}</span>
                  <Badge variant={ORIGIN_TONE[origin]}>{ORIGIN_LABEL[origin]}</Badge>
                </span>
                <TemplateText text={t.template.template} className="text-[11px] text-md" />
                <span className="flex items-center gap-2" title="Its hit rate, shrunk toward the whole library's: a new template starts at the library's rate">
                  <span className="block h-1 flex-1 bg-s2" aria-hidden="true">
                    <span className="block h-full bg-accent" style={{ width: `${Math.round(t.promise * 100)}%` }} />
                  </span>
                  <span className="font-data text-[10px] text-lo">{Math.round(t.promise * 100)}%</span>
                </span>
                <span className="font-data text-[10px] text-lo">
                  {STRUCTURE_SHORT[t.template.structure] ?? t.template.structure} · {s.tries ? `${s.tries} tries · ${s.hits} hits${s.bestSharpe != null ? ` · best ${s.bestSharpe.toFixed(2)}` : ''}` : 'not tried yet'}
                  {!t.template.enabled ? ' · off' : ''}
                </span>
              </button>
              <Checkbox className="mt-2" label="Add to a campaign" checked={picked.includes(t.template.id)} onChange={(e) => onPick(t.template.id, e.target.checked)} />
            </li>
          );
        })}
        {shown.length === 0 ? <li className="text-sm text-lo">No template matches.</li> : null}
      </ul>
    </div>
  );
}
