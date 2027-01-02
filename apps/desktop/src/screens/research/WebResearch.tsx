import { useEffect, useState } from 'react';
import { Button, Callout, Checkbox, Field, NativeSelect, Textarea } from '@pitwall/ui';
import { api, errorMessage, type PublicPage, type PublicResearch, type ResearchModel } from '../../ipc';

function sourceUrl(value: string) {
  try {
    const url = new URL(value);
    return ['https:', 'http:'].includes(url.protocol) && !url.username && !url.password ? url.href : null;
  } catch {
    return null;
  }
}

export function WebResearch({ source }: { source?: { url: string } | null } = {}) {
  const [models, setModels] = useState<ResearchModel[] | null>(null);
  const [selection, setSelection] = useState('');
  const [question, setQuestion] = useState('');
  const [links, setLinks] = useState('');
  const [search, setSearch] = useState(true);
  const [pages, setPages] = useState<PublicPage[]>([]);
  const [answer, setAnswer] = useState<PublicResearch | null>(null);
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (source && sourceUrl(source.url)) {
      setLinks((previous) => [...new Set([...previous.split(/\s+/).filter(Boolean), source.url])].join('\n'));
    }
  }, [source]);
  useEffect(() => {
    let mounted = true;
    let generation = 0;
    const refresh = () => {
      const request = ++generation;
      api.researchModels().then((list) => {
        if (!mounted || request !== generation) return;
        setModels(list);
        const initial = list.findIndex((entry) => entry.canSearch && entry.isDefault);
        const web = list.findIndex((entry) => entry.canSearch);
        const index = initial >= 0 ? initial : web >= 0 ? web : 0;
        setSelection(list.length ? String(index) : '');
        setSearch(list[index]?.canSearch ?? false);
      }).catch((error) => { if (mounted && request === generation) setProblem(errorMessage(error)); });
    };
    refresh();
    window.addEventListener('pw:ai-changed', refresh);
    return () => { mounted = false; window.removeEventListener('pw:ai-changed', refresh); };
  }, []);
  const model = selection ? models?.[Number(selection)] : undefined;
  const urls = [...new Set(links.split(/\s+/).filter(Boolean))];
  const validUrls = urls.length <= 4 && urls.every(sourceUrl);

  async function run() {
    if (!model || !question.trim()) return;
    setBusy(true);
    setAnswer(null);
    setProblem('');
    try {
      setAnswer(await api.publicResearch(question, [model.provider, model.model], urls, search));
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function read() {
    setBusy(true);
    setProblem('');
    setPages([]);
    try {
      const results = await Promise.allSettled(urls.map((url) => api.readPublicPage(url)));
      const loaded = results.flatMap((result) => result.status === 'fulfilled' ? [result.value] : []);
      setPages(loaded);
      const failures = results.flatMap((result, i) => result.status === 'rejected' ? [`Source ${i + 1} · ${errorMessage(result.reason)}`] : []);
      setProblem(failures.join('\n'));
    } finally {
      setBusy(false);
    }
  }

  return <div className="grid gap-4">
    <Field label="Public source URLs" hint="Use up to four web pages or PDFs. You can read the raw text without AI.">
      <Textarea rows={3} value={links} disabled={busy} onChange={(event) => setLinks(event.target.value)} />
    </Field>
    <Button className="justify-self-start" variant="outline" loading={busy && !answer} disabled={busy || !urls.length || !validUrls} onClick={() => void read()}>Read source pages</Button>
    {pages.map((page) => <details key={page.url} className="border border-border p-2">
      <summary className="cursor-pointer break-words text-sm text-hi">{page.title || page.url}</summary>
      <pre className="mt-2 max-h-64 overflow-auto whitespace-pre-wrap break-words text-xs text-md">{page.text}</pre>
    </details>)}
    <Checkbox label="Use live web search" checked={search} disabled={busy || !models?.some((entry) => entry.canSearch)} onChange={(event) => {
      const enabled = event.target.checked;
      setSearch(enabled);
      if (enabled && !model?.canSearch) {
        const defaultWeb = models?.findIndex((entry) => entry.canSearch && entry.isDefault) ?? -1;
        const firstWeb = models?.findIndex((entry) => entry.canSearch) ?? -1;
        setSelection(String(defaultWeb >= 0 ? defaultWeb : firstWeb));
      }
    }} />
    <Field label={search ? 'Model with live web search' : 'Text model for these sources'}>
      <NativeSelect value={selection} onChange={(event) => setSelection(event.target.value)} disabled={busy || !models?.length}>
        {!models?.length ? <option value="">{models ? 'No AI model connected' : 'Loading connected models…'}</option> : null}
        {models?.map((entry, i) => !search || entry.canSearch
          ? <option key={`${entry.provider}/${entry.model}`} value={i}>{entry.provider} · {entry.model}</option>
          : null)}
      </NativeSelect>
    </Field>
    <Field label="Public research question" hint="The selected provider receives this text and may charge for search. Add public URLs when particular pages matter.">
      <Textarea rows={5} maxLength={6000} value={question} disabled={busy} onChange={(event) => setQuestion(event.target.value)} />
    </Field>
    <Button className="justify-self-start" variant="accent" loading={busy} disabled={!model || !question.trim() || busy || !validUrls || (!search && !urls.length)} onClick={() => void run()}>Run research</Button>
    {models && !models.length ? <p className="text-xs text-lo">Connect a web-enabled provider in Settings → AI &amp; crew and open Web research again.</p> : null}
    {problem ? <Callout tone="danger" title="Research could not run">{problem}</Callout> : null}
    {answer ? <div className="grid gap-3 border-t border-border pt-3">
      <p className="text-xs text-lo">{answer.provider} · {answer.model} · {answer.searches} reported searches</p>
      <p className="whitespace-pre-wrap text-sm text-hi">{answer.report.summary}</p>
      {answer.report.gaps ? <p className="whitespace-pre-wrap text-xs text-md">{answer.report.gaps}</p> : null}
      {answer.report.sources.length ? <ul className="grid gap-2">
        {answer.report.sources.map((source, i) => {
          const url = sourceUrl(source.url);
          return <li key={`${i}:${source.url}`} className="border border-border p-2">
            {url ? <a className="break-words text-sm text-accent-ink underline" href={url} target="_blank" rel="noreferrer">{source.title || url}</a> : <span className="text-sm text-hi">{source.title}</span>}
            <p className="mt-1 text-xs text-md">{source.finding}</p>
          </li>;
        })}
      </ul> : null}
    </div> : null}
  </div>;
}
