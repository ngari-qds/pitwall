import { useEffect, useMemo, useRef, useState } from 'react';
import { cn } from '@pitwall/ui';
import { ArrowRight, BookOpen, Columns3, Command, Layers, MessageSquareText, Rocket, Search, Zap, type LucideIcon } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type AlphaRow, type FieldHit, type HypothesisCard } from '../ipc';
import { runBestDirection } from '../lib/bestDirection';
import { openInResearch } from '../lib/hypothesis';
import { openAlpha, openField, openSettings } from '../lib/intent';
import { looksLikeAlphaId, score } from '../lib/palette';
import { THEMES, applyTheme } from '../lib/theme';
import { musicControl, musicPlaying } from '../lib/music';
import { BACKDROPS, applyBackdrop } from '../lib/backdrop';
import { current as localCurrent, next as localNext, previous as localPrevious, toggle as localToggle } from '../lib/player';
import { SCREENS, type Screen } from './AppBar';
import { AskView } from './AskView';

interface Item {
  id: string;
  group: 'Ask' | 'Go to' | 'Do' | 'Hypotheses' | 'Alpha' | 'Alphas' | 'Data fields';
  label: string;
  hint?: string;
  icon: LucideIcon;
  /** Extra words that should find it. */
  words?: string;
  run: () => void | Promise<unknown>;
  /** Keeps the palette open (the answer shows in it). */
  stay?: boolean;
}

const SETTINGS: [string, string, string][] = [
  ['appearance', 'Appearance', 'theme day night'],
  ['notifications', 'Notifications', 'os notices daily digest summary'],
  ['session', 'Session', 'account sign out keychain'],
  ['simulation', 'Simulation', 'concurrency at once slots superalpha campaigns turns daily budget planner'],
  ['ai', 'AI & crew', 'ai llm provider api key model openrouter claude openai crew roles charters'],
  ['tag', 'Alpha tag', 'pitwall tag handle label'],
  ['rulebook', 'Rulebook', 'thresholds priors region rules'],
  ['installation', 'Data & backups', 'backup restore export import settings templates move machine folder synced'],
];

/**
 * The command palette (Ctrl+K or ⌘K): any screen, settings section, hypothesis or alpha, and the
 * actions people reach for most, found by typing a few letters. Arrow keys move, Enter runs, Escape
 * closes.
 */
export function CommandPalette({ open, onClose, onNavigate }: { open: boolean; onClose: () => void; onNavigate: (s: Screen) => void }) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const [hypotheses, setHypotheses] = useState<HypothesisCard[]>([]);
  const [asking, setAsking] = useState<string | null>(null);
  const [fields, setFields] = useState<FieldHit[]>([]);
  const [alphas, setAlphas] = useState<AlphaRow[]>([]);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setActive(0);
    setAsking(null);
    api
      .ledgerOverview()
      .then((o) => setHypotheses(o.hypotheses))
      .catch(() => setHypotheses([]));
  }, [open]);

  const items = useMemo<Item[]>(() => {
    const go = (s: Screen) => () => onNavigate(s);
    const task = (label: string, p: () => Promise<unknown>) => async () => {
      try {
        await p();
        toast.success(label);
      } catch (e) {
        toast.error(errorMessage(e));
      }
    };
    const base: Item[] = [
      ...SCREENS.map((s) => ({ id: `go:${s.id}`, group: 'Go to' as const, label: s.label, hint: `Ctrl+${s.key}`, icon: s.icon, words: s.group, run: go(s.id) })),
      ...SETTINGS.map(([id, label, words]) => ({ id: `set:${id}`, group: 'Go to' as const, label: `Settings · ${label}`, icon: ArrowRight, words, run: () => openSettings(id) })),
      { id: 'do:best', group: 'Do', label: 'Best direction now', hint: 'plan and start the best mission', icon: Rocket, words: 'autopilot mission research recommend start one click', run: () => void runBestDirection() },
      { id: 'do:digest', group: 'Do', label: 'Send the daily digest now', hint: 'what ran, ready to submit, quota', icon: Zap, words: 'summary report notification today', run: () => void api.digestNow().catch((e) => toast.error(errorMessage(e))) },
      { id: 'do:transfer', group: 'Do', label: 'Carry winners to other regions', hint: 'on the Data screen', icon: Zap, words: 'transfer cross region move copy', run: go('data') },
      { id: 'do:ensemble', group: 'Do', label: 'Build a SuperAlpha from your best uncorrelated set', hint: 'Workbench · SuperAlpha · Selections', icon: Zap, words: 'ensemble superalpha combine diversify', run: go('workbench') },
      { id: 'do:backup', group: 'Do', label: 'Back up now', hint: 'a consistent copy of your records', icon: Zap, words: 'backup database', run: task('Backed up', () => api.backupNow()) },
      { id: 'do:export', group: 'Do', label: 'Export alphas as CSV', hint: 'into the exports folder', icon: Zap, words: 'download spreadsheet', run: task('Exported your alphas (Settings · Data & backups shows the file)', () => api.exportData('alphas', 'csv')) },
      { id: 'do:access', group: 'Do', label: 'Sync what this account may use', hint: 'regions, universes, settings', icon: Zap, words: 'options access fetch', run: task('Queued on the Data screen', () => api.syncQueue({ job: 'access' })) },
      { id: 'do:catalog', group: 'Do', label: 'Fetch the missing catalog', hint: 'datasets and fields', icon: Zap, words: 'sync fields datasets', run: task('Queued on the Data screen', () => api.syncQueue({ job: 'catalog', scopes: [], fields: true, mode: { kind: 'missing' }, datasets: [] })) },
      { id: 'do:alphas', group: 'Do', label: 'Fetch your submitted alphas', hint: 'with daily PnL', icon: Zap, words: 'sync alphas pnl', run: task('Queued on the Data screen', () => api.syncQueue({ job: 'alphas', full: false, scope: {}, set: 'submitted' })) },
      { id: 'do:retry', group: 'Do', label: 'Retry failed simulations', hint: 'results BRAIN has are re-read for free', icon: Zap, words: 'queue failed again', run: task('Failed jobs go again', () => api.queueRetry()) },
      // What plays inside Pitwall first; else Spotify.
      { id: 'do:music:toggle', group: 'Do', label: 'Music: play or pause', hint: 'in Pitwall, else Spotify', icon: Zap, words: 'spotify radio song track resume stop', run: () => void (localCurrent() ? localToggle() : musicControl({ action: musicPlaying() ? 'pause' : 'play' })) },
      { id: 'do:music:next', group: 'Do', label: 'Music: next track', icon: Zap, words: 'spotify radio skip song station', run: () => void (localCurrent() ? localNext() : musicControl({ action: 'next' })) },
      { id: 'do:music:previous', group: 'Do', label: 'Music: previous track', icon: Zap, words: 'spotify radio back song station', run: () => void (localCurrent() ? localPrevious() : musicControl({ action: 'previous' })) },
      ...BACKDROPS.map((b): Item => ({ id: `do:backdrop:${b.id}`, group: 'Do', label: `Background: ${b.label}`, hint: b.hint, icon: Zap, words: 'appearance wallpaper backdrop page', run: () => applyBackdrop(b.id) })),
      ...THEMES.map((t): Item => ({ id: `do:theme:${t.id}`, group: 'Do', label: t.id === 'system' ? 'Theme: follow the system' : `Theme: ${t.label}`, hint: t.hint, icon: Zap, words: `appearance colours palette ${t.dark === null ? 'auto' : t.dark ? 'dark' : 'light'}`, run: () => applyTheme(t.id) })),
      { id: 'do:signout', group: 'Do', label: 'Sign out', hint: 'your records stay on this machine', icon: Zap, words: 'logout', run: () => api.signOut(false) },
    ];
    const hyps: Item[] = hypotheses.map((c) => ({
      id: `h:${c.hypothesis.id}`,
      group: 'Hypotheses',
      label: c.hypothesis.title,
      hint: `${c.hypothesis.status} · ${c.counts.total} trial(s)`,
      icon: BookOpen,
      words: `${c.hypothesis.idea} ${c.hypothesis.status}`,
      run: () => openInResearch(c.hypothesis.id),
    }));
    return [...base, ...hyps];
  }, [hypotheses, onNavigate]);

  const results = useMemo(() => {
    const q = query.trim();
    const found = q
      ? items
          .map((it) => ({ it, s: Math.max(score(q, it.label) * 2, score(q, `${it.label} ${it.words ?? ''} ${it.hint ?? ''}`)) }))
          .filter((x) => x.s > 0)
          .sort((a, b) => b.s - a.s)
          .map((x) => x.it)
      : items.filter((it) => it.group !== 'Hypotheses');
    // Fields after what the palette itself holds: a screen or action named like a field stays first.
    for (const f of fields) {
      found.push({
        id: `f:${f.id}`,
        group: 'Data fields',
        label: f.id,
        hint: [f.description, f.datasetId].filter(Boolean).join(' · ') || f.kind,
        icon: Columns3,
        run: () => openField(f.id),
      });
    }
    for (const a of alphas) {
      if (found.some((x) => x.id === `a:${a.alphaId}`)) continue;
      found.push({
        id: `as:${a.alphaId}`,
        group: 'Alphas',
        label: a.name || a.alphaId,
        hint: [a.alphaId, a.region && `${a.region} D${a.delay ?? ''}`, a.is?.sharpe != null && `Sharpe ${a.is.sharpe.toFixed(2)}`].filter(Boolean).join(' · '),
        icon: Layers,
        run: () => openAlpha(a.alphaId),
      });
    }
    // A question (or a few words) can also be asked of your records.
    if (q.length >= 3) {
      const ask: Item = { id: 'ask', group: 'Ask', label: `Ask your records: “${q}”`, hint: 'hypotheses, notes, lessons, journals…', icon: MessageSquareText, stay: true, run: () => setAsking(q) };
      if (q.endsWith('?') || q.split(/\s+/).length >= 3 || found.length === 0) found.unshift(ask);
      else found.push(ask);
    }
    if (looksLikeAlphaId(q)) {
      found.unshift({ id: `a:${q}`, group: 'Alpha', label: `Open alpha ${q}`, hint: 'its detail on the Alphas screen', icon: ArrowRight, run: () => openAlpha(q) });
    }
    return found.slice(0, 40);
  }, [items, query, fields, alphas]);

  // Data fields from the synced catalog, a moment after typing stops.
  useEffect(() => {
    const q = query.trim();
    if (!open || q.length < 2 || looksLikeAlphaId(q)) {
      setFields([]);
      return;
    }
    const id = setTimeout(() => {
      api
        .catalogSearch(q, null, 8)
        .then(setFields)
        .catch(() => setFields([]));
    }, 150);
    return () => clearTimeout(id);
  }, [open, query]);

  // Your alphas whose name or expression holds what you typed.
  useEffect(() => {
    const q = query.trim();
    if (!open || q.length < 3 || looksLikeAlphaId(q)) {
      setAlphas([]);
      return;
    }
    const id = setTimeout(() => {
      Promise.all([api.alphas({ nameContains: q, order: 'sharpeDesc', limit: 5 }), api.alphas({ codeContains: q, order: 'sharpeDesc', limit: 5 })])
        .then(([a, b]) => {
          const seen = new Set<string>();
          setAlphas([...a, ...b].filter((r) => !seen.has(r.alphaId) && seen.add(r.alphaId)).slice(0, 8));
        })
        .catch(() => setAlphas([]));
    }, 200);
    return () => clearTimeout(id);
  }, [open, query]);

  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  if (!open) return null;

  const run = (it: Item | undefined) => {
    if (!it) return;
    if (!it.stay) onClose();
    void it.run();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-black/40 px-4 pt-[12vh]" onMouseDown={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        className={cn('ah ah-step-forward w-full border border-border bg-s1 shadow-card', asking ? 'max-w-2xl' : 'max-w-xl')}
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.preventDefault();
            if (asking) setAsking(null);
            else onClose();
          } else if (asking) {
            return;
          } else if (e.key === 'Tab') {
            // The search field is the only stop: focus stays in the palette.
            e.preventDefault();
          } else if (e.key === 'ArrowDown') {
            e.preventDefault();
            setActive((a) => Math.min(results.length - 1, a + 1));
          } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            setActive((a) => Math.max(0, a - 1));
          } else if (e.key === 'Enter') {
            e.preventDefault();
            run(results[active]);
          }
        }}
      >
        {asking ? (
          <AskView question={asking} onBack={() => setAsking(null)} onClose={onClose} onNavigate={onNavigate} />
        ) : (
        <>
        <div className="flex items-center gap-2 border-b border-border px-3">
          <Search className="h-4 w-4 shrink-0 text-lo" aria-hidden="true" />
          <input
            ref={input}
            autoFocus
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-results"
            aria-activedescendant={results[active] ? `palette-${active}` : undefined}
            aria-autocomplete="list"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="A screen, an alpha (id, name or expression), a data field, or what to do…"
            className="h-12 min-w-0 flex-1 bg-transparent text-sm text-hi outline-none placeholder:text-lo"
          />
          <kbd className="border border-border px-1.5 py-0.5 font-data text-[10px] text-lo">Esc</kbd>
        </div>
        <ul ref={list} id="palette-results" role="listbox" aria-label="Results" className="max-h-[52vh] overflow-y-auto py-1">
          {results.length === 0 ? <li className="px-4 py-6 text-center text-sm text-md">Nothing matches “{query}”.</li> : null}
          {results.map((it, i) => {
            const Icon = it.icon;
            const header = i === 0 || results[i - 1].group !== it.group;
            return (
              <li key={it.id} role="presentation">
                {header ? <p className="px-4 pb-1 pt-2 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{it.group}</p> : null}
                <div
                  id={`palette-${i}`}
                  data-index={i}
                  role="option"
                  aria-selected={i === active}
                  onMouseMove={() => setActive(i)}
                  onClick={() => run(it)}
                  className={cn('mx-1 flex cursor-pointer items-center gap-3 px-3 py-2', i === active ? 'bg-accent/10 text-hi' : 'text-md')}
                >
                  <Icon className={cn('h-4 w-4 shrink-0', i === active ? 'text-accent-ink' : 'text-lo')} aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate text-sm">{it.label}</span>
                  {it.hint ? <span className="max-w-[45%] truncate text-[11px] text-lo">{it.hint}</span> : null}
                </div>
              </li>
            );
          })}
        </ul>
        </>
        )}
        <p className="flex items-center gap-2 border-t border-border px-4 py-2 text-[10px] text-lo">
          <Command className="h-3 w-3" aria-hidden="true" /> K opens this anywhere · ↑ ↓ move · Enter runs · a question asks your records
        </p>
      </div>
    </div>
  );
}
