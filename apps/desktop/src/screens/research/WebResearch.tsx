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

export function WebResearch() {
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
    let mounted = true;
    api.researchModels().then((list) => {
      if (!mounted) return;
      setModels(list);
      const initial = list.findIndex((entry) => entry.canSearch && entry.isDefault);
      const web = list.findIndex((entry) => entry.canSearch);
      const index = initial >= 0 ? initial : web >= 0 ? web : 0;
      setSelection(list.length ? String(index) : '');
      setSearch(list[index]?.canSearch ?? false);
    }).catch((error) => { if (mounted) setProblem(errorMessage(error)); });
    return () => { mounted = false; };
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
    <Field label="Research model">
      <NativeSelect value={selection} onChange={(event) => {
        const value = event.target.value;
        setSelection(value);
        setSearch(models?.[Number(value)]?.canSearch ?? false);
      }} disabled={busy || !models?.length}>
        {!models?.length ? <option value="">{models ? 'No AI model connected' : 'Loading connected models…'}</option> : null}
        {models?.map((entry, i) => <option key={`${entry.provider}/${entry.model}`} value={i}>{entry.provider} · {entry.model}{entry.canSearch ? ' · web' : ''}</option>)}
      </NativeSelect>
    </Field>
    <Checkbox label="Let the model search for additional public sources" checked={search} disabled={busy || !model?.canSearch} onChange={(event) => setSearch(event.target.checked)} />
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
