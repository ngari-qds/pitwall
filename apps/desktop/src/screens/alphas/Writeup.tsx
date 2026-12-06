import { useEffect, useRef, useState } from 'react';
import toast from 'react-hot-toast';
import { Badge, Button, Callout, Field, Input, Textarea, cn } from '@pitwall/ui';
import { ArrowRight, Copy, Play, Save, Sparkles } from 'lucide-react';
import { api, errorMessage, type WriteupDraft, type WriteupView } from '../../ipc';
import { copyText } from '../../components/AlphaActions';

const STATE: Record<WriteupView['state'], { label: string; tone: 'neutral' | 'accent' | 'success' | 'gold' | 'danger' }> = {
  none: { label: 'Not started', tone: 'neutral' },
  drafted: { label: 'Draft', tone: 'neutral' },
  queued: { label: 'Re-simulating', tone: 'accent' },
  described: { label: 'Described', tone: 'success' },
  ready: { label: 'Described on BRAIN', tone: 'success' },
  mismatch: { label: 'Not the same alpha', tone: 'danger' },
  failed: { label: 'Stopped', tone: 'gold' },
};

const TEXTS: { key: keyof Omit<WriteupDraft, 'names' | 'title'>; label: string; hint: string; rows: number }[] = [
  { key: 'hypothesis', label: 'HYPOTHESIS (comment)', hint: 'One or two sentences: the idea and which way it predicts returns.', rows: 2 },
  { key: 'implementation', label: 'IMPLEMENTATION (comment)', hint: 'How the code does it: every operator in order, its lookbacks and the sign.', rows: 2 },
  { key: 'idea', label: 'Idea', hint: 'One or two sentences for the description.', rows: 2 },
  { key: 'dataRationale', label: 'Rationale for data used', hint: 'Name every data field and why it carries the signal.', rows: 3 },
  { key: 'operatorRationale', label: 'Rationale for operators used', hint: 'Name every operator, what it does here and why.', rows: 3 },
];

function fmt(v: number | null): string {
  return v == null ? '—' : Math.abs(v) >= 10 ? v.toFixed(1) : v.toFixed(3);
}

/**
 * The write-up of an alpha that passed its checks: the expression split into named steps under a
 * HYPOTHESIS / IMPLEMENTATION comment, and the description (Idea, Rationale for data used, Rationale
 * for operators used). Pitwall splits the code itself; the AI names the steps and writes the text from
 * the operators' and fields' descriptions, and every draft is checked against the alpha. The rewrite
 * is re-simulated with the same settings; only when its numbers match the original's are the name and
 * description written on BRAIN and its submission check run. Submitting stays your click.
 */
export function Writeup({ alphaId, onOpen }: { alphaId: string; onOpen: (alphaId: string) => void }) {
  const [view, setView] = useState<WriteupView | null>(null);
  const [draft, setDraft] = useState<WriteupDraft | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<'write' | 'save' | 'queue' | null>(null);
  const dirty = useRef(false);

  function take(v: WriteupView, keepEdits = false) {
    setView(v);
    if (!keepEdits || !dirty.current) {
      setDraft(v.draft);
      dirty.current = false;
    }
  }

  useEffect(() => {
    let live = true;
    setView(null);
    setDraft(null);
    setError(null);
    dirty.current = false;
    api
      .writeupAdvance(alphaId)
      .then((v) => live && take(v))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [alphaId]); // eslint-disable-line react-hooks/exhaustive-deps

  // While it runs, look again every few seconds.
  const running = view?.state === 'queued';
  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => {
      api
        .writeupView(alphaId)
        .then((v) => take(v, true))
        .catch(() => undefined);
    }, 4000);
    return () => clearInterval(t);
  }, [running, alphaId]); // eslint-disable-line react-hooks/exhaustive-deps

  function edit(change: Partial<WriteupDraft>) {
    if (!draft) return;
    dirty.current = true;
    setDraft({ ...draft, ...change });
  }

  async function act(kind: 'write' | 'save' | 'queue') {
    setBusy(kind);
    setError(null);
    try {
      if (kind === 'write') {
        const v = await api.writeupWrite(alphaId);
        take(v);
        toast.success(v.fromAi ? (v.problems.length ? 'Drafted; fix what is listed before it is simulated' : 'Drafted and checked against the alpha') : 'No AI connected: plain step names; write the text yourself');
      } else if (kind === 'save') {
        if (draft) take(await api.writeupSave(alphaId, draft));
      } else {
        let v = view;
        if (dirty.current && draft) v = await api.writeupSave(alphaId, draft);
        if (v?.problems.length) {
          take(v);
          throw new Error('fix the problems listed first');
        }
        take(await api.writeupQueue(alphaId));
        toast.success('Re-simulating the rewrite with the same settings. Nothing is submitted.');
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  if (!view) {
    return error ? <Callout tone="danger" title="Write-up">{error}</Callout> : <p className="text-xs text-lo">Loading…</p>;
  }
  const st = STATE[view.state];
  const editable = view.state === 'drafted' || view.state === 'failed' || view.state === 'mismatch';
  const d = draft ?? view.draft;
  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Badge variant={st.tone}>{st.label}</Badge>
          {view.state !== 'none' ? <span className="text-[11px] text-lo">{view.fromAi ? 'written by the AI' : 'written by you'}</span> : null}
        </div>
        <div className="flex flex-wrap gap-2">
          {view.state === 'none' || editable ? (
            <Button size="sm" variant={view.state === 'none' ? 'accent' : 'ghost'} onClick={() => act('write')} loading={busy === 'write'}>
              {busy !== 'write' ? <Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> : null} {view.state === 'none' ? 'Write with AI' : 'Write again'}
            </Button>
          ) : null}
          {editable && dirty.current ? (
            <Button size="sm" variant="outline" onClick={() => act('save')} loading={busy === 'save'}>
              {busy !== 'save' ? <Save className="h-3.5 w-3.5" aria-hidden="true" /> : null} Save
            </Button>
          ) : null}
          {editable ? (
            <Button size="sm" variant="accent" onClick={() => act('queue')} loading={busy === 'queue'} disabled={!dirty.current && view.problems.length > 0} title="Re-simulates the rewritten code with the original's settings; when its numbers match, writes the name and description on BRAIN. Never runs the submission check or asks for correlations, never submits.">
              {busy !== 'queue' ? <Play className="h-3.5 w-3.5" aria-hidden="true" /> : null} Re-simulate & describe
            </Button>
          ) : null}
        </div>
      </div>

      {view.state === 'none' ? (
        <p className="text-xs leading-relaxed text-md">
          Pitwall splits the expression into one step per operator; the AI names each step and writes the HYPOTHESIS and IMPLEMENTATION comment and the description from the operators&apos; and fields&apos; own descriptions. The draft is checked against the alpha, the rewrite is re-simulated, and only a rewrite with the original&apos;s numbers is described on BRAIN. The submission check (correlations included) and submitting are yours to run.
        </p>
      ) : null}
      {view.note ? <p className="text-[11px] text-lo">{view.note}</p> : null}
      {error ? <Callout tone="danger" title="Problem">{error}</Callout> : null}
      {view.message ? (
        <Callout tone={view.state === 'ready' ? 'success' : view.state === 'mismatch' ? 'danger' : view.state === 'failed' ? 'gold' : 'accent'} title={st.label}>
          {view.message}
        </Callout>
      ) : null}

      {view.state !== 'none' ? (
        <section aria-label="Steps" className="grid gap-1.5">
          <h5 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Steps</h5>
          {view.steps.length === 0 ? <p className="text-xs text-md">No operator to name: the expression stays as it is under the comment.</p> : null}
          {view.steps.map((s) => (
            <div key={s.key} className="grid grid-cols-[52px_minmax(0,1fr)_minmax(120px,200px)] items-center gap-2">
              <span className="font-data text-[11px] text-lo">{s.label}</span>
              <code className="truncate font-data text-xs text-md" title={s.full}>{s.code}</code>
              <Input aria-label={`Name of ${s.label}`} value={d.names[s.key] ?? ''} disabled={!editable} onChange={(e) => edit({ names: { ...d.names, [s.key]: e.target.value } })} className="h-8 font-data text-xs" />
            </div>
          ))}
          <p className="font-data text-[11px] text-lo">last line: {view.resultLine}</p>
        </section>
      ) : null}

      {view.state !== 'none' ? (
        <div className="grid gap-3">
          <Field label="Name" hint={`BRAIN shows ${view.namePrefix}${d.title.trim() || '…'}`}>
            <div className="flex items-center gap-1">
              <span className="font-data text-xs text-lo">{view.namePrefix}</span>
              <Input aria-label="Title" value={d.title} disabled={!editable} onChange={(e) => edit({ title: e.target.value })} className="h-8 font-data text-xs" />
            </div>
          </Field>
          {TEXTS.map((t) => (
            <Field key={t.key} label={t.label} hint={t.hint}>
              <Textarea value={d[t.key]} rows={t.rows} disabled={!editable} onChange={(e) => edit({ [t.key]: e.target.value } as Partial<WriteupDraft>)} className="text-xs" />
            </Field>
          ))}
        </div>
      ) : null}

      {view.problems.length && editable ? (
        <Callout tone="gold" title={dirty.current ? 'Before your edits were saved' : 'Fix before it is simulated'}>
          <ul className="grid list-disc gap-0.5 pl-4 text-xs">
            {view.problems.map((p) => <li key={p}>{p}</li>)}
          </ul>
        </Callout>
      ) : null}

      {view.code ? (
        <section aria-label="Rewritten code">
          <div className="flex items-center justify-between">
            <h5 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Rewritten code</h5>
            <Button size="sm" variant="ghost" onClick={() => copyText(view.code ?? '', 'Code')}>
              <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
            </Button>
          </div>
          <pre className="mt-1 max-h-64 overflow-auto whitespace-pre-wrap border border-border bg-s2 p-3 font-data text-[11px] leading-relaxed text-hi">{view.code}</pre>
        </section>
      ) : null}
      {view.state !== 'none' && view.description.replace(/Idea:|Rationale for (data|operators) used:|\s/g, '') ? (
        <section aria-label="Description">
          <div className="flex items-center justify-between">
            <h5 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Description</h5>
            <Button size="sm" variant="ghost" onClick={() => copyText(view.description, 'Description')}>
              <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
            </Button>
          </div>
          <pre className="mt-1 max-h-64 overflow-auto whitespace-pre-wrap border border-border bg-s2 p-3 font-body text-xs leading-relaxed text-hi">{view.description}</pre>
        </section>
      ) : null}

      {view.comparison.length ? (
        <section aria-label="Original and rewrite">
          <h5 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Original and rewrite</h5>
          <table className="mt-1 w-full text-xs">
            <thead>
              <tr className="text-left text-[11px] text-lo">
                <th className="font-normal">Metric</th>
                <th className="text-right font-normal">Original</th>
                <th className="text-right font-normal">Rewrite</th>
              </tr>
            </thead>
            <tbody>
              {view.comparison.map((r) => (
                <tr key={r.metric} className={cn(!r.same && 'text-danger-ink')}>
                  <td className="capitalize">{r.metric}</td>
                  <td className="text-right font-data tabular-nums">{fmt(r.original)}</td>
                  <td className="text-right font-data tabular-nums">{fmt(r.rewritten)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      ) : null}

      {view.newAlphaId && view.state === 'ready' ? (
        <div className="grid gap-1">
          <Button size="sm" variant="accent" onClick={() => onOpen(view.newAlphaId ?? '')} className="justify-self-start">
            <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" /> Open {view.newAlphaId} to check &amp; submit
          </Button>
          <p className="text-[11px] text-lo">Pitwall does not run the submission check or ask for correlations; run them from the alpha when you choose.</p>
        </div>
      ) : null}
    </div>
  );
}
