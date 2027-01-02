import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ArrowLeft, ArrowRight, Plus, X } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Field, Input } from '@pitwall/ui';
import { errorMessage } from '../ipc';

type Page = { url: string; title: string; text: string; links: string[]; via: string };
type Tab = { id: number; history: Page[]; index: number };
const emptyTab = (id: number): Tab => ({ id, history: [], index: -1 });

export function PilotBrowser() {
  const [tabs, setTabs] = useState<Tab[]>([emptyTab(1)]);
  const [active, setActive] = useState(1);
  const [url, setUrl] = useState('');
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState<number[]>([]);
  const [error, setError] = useState('');
  const sequence = useRef(1);
  const inflight = useRef(new Set<number>());
  const tab = tabs.find((item) => item.id === active);
  const page = tab?.history[tab.index];
  useEffect(() => { setUrl(page?.url ?? ''); setQuery(''); setError(''); }, [active, page?.url]);
  const matches = query.trim() && page ? page.text.split('\n').filter((line) => line.toLowerCase().includes(query.trim().toLowerCase())).slice(0, 12) : null;

  async function visit(target: string) {
    if (!target.trim() || inflight.current.has(active)) return;
    const id = active;
    inflight.current.add(id);
    setBusy([...inflight.current]); setError('');
    try {
      const result = await invoke<Page>('pilot_read_page', { url: target.trim() });
      setTabs((old) => old.map((item) => {
        if (item.id !== id) return item;
        const history = [...item.history.slice(0, item.index + 1), result].slice(-10);
        return { ...item, history, index: history.length - 1 };
      }));
    } catch (reason) { setError(errorMessage(reason)); }
    finally { inflight.current.delete(id); setBusy([...inflight.current]); }
  }

  function move(delta: number) {
    setTabs((old) => old.map((item) => item.id === active ? { ...item, index: item.index + delta } : item));
  }

  function go(event: FormEvent) { event.preventDefault(); void visit(url); }
  function add() {
    const id = ++sequence.current;
    setTabs((old) => [...old, emptyTab(id)]);
    setActive(id);
  }

  function close(id: number) {
    const rest = tabs.filter((item) => item.id !== id);
    if (!rest.length) rest.push(emptyTab(++sequence.current));
    if (id === active) setActive(rest[0].id);
    setTabs(rest);
  }

  return <details className="rounded border border-border p-2.5">
    <summary className="cursor-pointer text-sm font-semibold">Research browser</summary>
    <div className="mt-2 grid gap-2">
      <p className="text-xs text-md">Open and inspect public sources in read-only tabs. Page text and links stay in Pitwall.</p>
      <div className="flex flex-wrap gap-1">
        {tabs.map((item, i) => <span key={item.id} className="inline-flex items-center rounded border border-border">
          <Button size="sm" variant={item.id === active ? 'outline' : 'ghost'} title={item.history[item.index]?.title} onClick={() => setActive(item.id)}>{`Tab ${i + 1}`}</Button>
          <button type="button" className="px-1.5 text-md" aria-label={`Close tab ${i + 1}`} onClick={() => close(item.id)}><X className="h-3 w-3" /></button>
        </span>)}
        <Button size="sm" variant="ghost" disabled={tabs.length >= 4} aria-label="New research tab" onClick={add}><Plus className="h-4 w-4" /></Button>
      </div>
      <form onSubmit={go} className="grid grid-cols-[auto_auto_minmax(0,1fr)_auto] items-end gap-1">
        <Button type="button" size="sm" variant="outline" aria-label="Previous research page" disabled={!tab || tab.index <= 0 || busy.includes(active)} onClick={() => move(-1)}><ArrowLeft className="h-4 w-4" /></Button>
        <Button type="button" size="sm" variant="outline" aria-label="Next research page" disabled={!tab || tab.index + 1 >= tab.history.length || busy.includes(active)} onClick={() => move(1)}><ArrowRight className="h-4 w-4" /></Button>
        <Field label="Public URL"><Input value={url} onChange={(e) => setUrl(e.target.value)} autoComplete="off" maxLength={2000} /></Field>
        <Button type="submit" size="sm" variant="accent" loading={busy.includes(active)} disabled={!url.trim()}>Open</Button>
      </form>
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {page ? <>
        <div className="flex flex-wrap items-center gap-1.5"><strong className="break-all text-sm">{page.title || page.url}</strong><Badge>{page.via}</Badge></div>
        <p className="break-all text-xs text-md">{page.url}</p>
        <Field label="Find in this page"><Input value={query} onChange={(e) => setQuery(e.target.value)} autoComplete="off" /></Field>
        <pre className="max-h-52 overflow-y-auto whitespace-pre-wrap break-words rounded border border-border p-2 text-xs">{matches ? matches.join('\n') || 'No matching passages.' : page.text || 'No readable text was returned.'}</pre>
        {page.links.length ? <details className="text-xs"><summary className="cursor-pointer">Follow links on this page</summary><ul className="mt-1 grid gap-1">
          {page.links.filter((link) => /^https?:\/\//i.test(link)).slice(0, 20).map((link, i) => <li key={i}><button type="button" className="break-all text-left text-accent-ink hover:underline" disabled={busy.includes(active)} onClick={() => void visit(link)}>{link}</button></li>)}
        </ul></details> : null}
      </> : null}
    </div>
  </details>;
}
