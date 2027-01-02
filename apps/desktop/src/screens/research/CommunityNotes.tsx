import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button, Callout, Card, Field, Input, NativeSelect, Textarea } from '@pitwall/ui';
import { api, errorMessage, type CommunityChart, type CommunityDraft, type CommunityEdit, type CommunityKind, type HypothesisView } from '../../ipc';

const TEMPLATES: Record<CommunityKind, string> = {
  question: 'What I am trying to understand\n\nWhat I have already tried\n\nThe specific question',
  tip: 'When this helps\n\nThe steps\n\nHow to check the result',
  idea: 'Research question\n\nWhy it might work\n\nHow to test it',
  discussion: 'Topic\n\nRelevant evidence\n\nOpen questions',
  feedback: 'Current behavior\n\nExpected behavior\n\nImpact and suggested change',
};
const EMPTY = { id: '', kind: 'question' as CommunityKind, title: '', body: '', updatedAt: 0 };
const METRICS = ['Sharpe', 'Fitness', 'Turnover'] as const;
const fmt = (value: number, index: number) => index === 2 ? `${(value * 100).toFixed(1)}%` : value.toFixed(2);

function chartImage(chart: CommunityChart) {
  const canvas = document.createElement('canvas');
  canvas.width = 760;
  canvas.height = 340;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Chart export is unavailable');
  ctx.fillStyle = '#111923';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = '#f1f5f9';
  ctx.font = 'bold 24px system-ui';
  ctx.fillText('In-sample research comparison', 28, 40);
  ctx.font = '14px system-ui';
  ctx.fillText('Baseline (blue) and variant (green). Each metric has its own scale.', 28, 70);
  METRICS.forEach((label, i) => {
    const y = 110 + i * 73;
    const values = [chart.original[i], chart.variant[i]];
    const low = Math.min(0, ...values);
    const high = Math.max(0, ...values);
    const span = high - low || 1;
    const x = (v: number) => 225 + (v - low) * 385 / span;
    ctx.fillStyle = '#f1f5f9';
    ctx.fillText(label, 28, y + 17);
    ctx.fillStyle = '#7b8794';
    ctx.fillRect(x(0), y - 5, 1, 50);
    values.forEach((v, row) => {
      ctx.fillStyle = row === 0 ? '#69b1ff' : '#67dfae';
      ctx.fillRect(Math.min(x(0), x(v)), y + row * 23, Math.abs(x(v) - x(0)), 17);
      ctx.fillText(fmt(v, i), 630, y + 14 + row * 23);
    });
  });
  return canvas.toDataURL('image/png');
}

export function CommunityNotes({ research }: { research?: HypothesisView | null }) {
  const [drafts, setDrafts] = useState<CommunityDraft[]>([]);
  const [draft, setDraft] = useState<CommunityDraft>(EMPTY);
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [originalId, setOriginalId] = useState('');
  const [variantId, setVariantId] = useState('');
  const [lesson, setLesson] = useState('');
  const [evidence, setEvidence] = useState<string>();
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [topic, setTopic] = useState('');
  const [notes, setNotes] = useState('');
  const [urls, setUrls] = useState('');
  const [useComparison, setUseComparison] = useState(false);
  const [preview, setPreview] = useState('');
  const trials = (research?.trials ?? []).filter((trial) => trial.state === 'done' && trial.alphaId
    && trial.sharpe != null && trial.fitness != null && trial.turnover != null);
  const original = trials.find(({ id }) => id === originalId);
  const variant = trials.find(({ id }) => id === variantId);
  const saved = drafts.find(({ id }) => id === draft.id);
  const canCopy = saved?.title === draft.title && saved.body === draft.body;
  useEffect(() => {
    setPreview('');
    if (draft.chart) {
      try { setPreview(chartImage(draft.chart)); }
      catch { /* The metric table remains available if the canvas is unavailable. */ }
    }
  }, [draft.chart]);
  useEffect(() => {
    let active = true;
    api.communityDrafts().then((result) => { if (active) setDrafts(result); })
      .catch((error) => { if (active) setError(errorMessage(error)); });
    return () => { active = false; };
  }, []);

  async function generate() {
    if (busy || (useComparison && (!research || !original || !variant || original.id === variant.id))) return;
    setBusy(true);
    setError('');
    try {
      const next = await invoke<CommunityDraft[]>('community_generate', { request: {
        kind: draft.kind, topic, notes, urls: urls.split(/\r?\n/).map((url) => url.trim()).filter(Boolean),
        comparison: useComparison && research ? [research.hypothesis.id, [originalId, variantId]] : null,
      } });
      setDrafts(next);
      setDraft(next[0]);
      setEvidence(undefined);
      setConfirmDelete(false);
      setNotice('Draft saved for review. Check the claims and sources before sharing.');
    } catch (error) {
      setError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function edit(op: CommunityEdit) {
    setBusy(true);
    setError('');
    try {
      const next = await api.communityDrafts(op);
      setDrafts(next);
      setDraft(op.type === 'save' ? next[0] : op.type === 'markPublished' ? next.find((entry) => entry.id === op.id) ?? EMPTY : EMPTY);
      setConfirmDelete(false);
      setEvidence(undefined);
    } catch (error) {
      setError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  function buildTip() {
    if (!research || !original || !variant || original.alphaId === variant.alphaId || !lesson.trim()) return;
    const chart: CommunityChart = {
      original: [original.sharpe!, original.fitness!, original.turnover!],
      variant: [variant.sharpe!, variant.fitness!, variant.turnover!],
    };
    const changes = METRICS.map((label, i) => `- ${label}: ${fmt(chart.original[i], i)} → ${fmt(chart.variant[i], i)}`).join('\n');
    const settingsNote = original.settings === variant.settings
      ? 'Both simulations used the same saved settings. Rerun on an untouched period before using the variant.'
      : 'The simulation settings differed. Rerun both expressions under identical settings to isolate the change.';
    const checks = research.integrity ? ` The ledger records ${research.integrity.attempts} attempts for this hypothesis. Treat the comparison as exploratory.` : '';
    setEvidence(JSON.stringify([original.alphaId, variant.alphaId].sort()));
    setDraft({ ...EMPTY, kind: 'tip', title: lesson.trim().split(/[.!?](?:\s|$)/)[0].slice(0, 150),
      body: `## What I tested\n${lesson.trim()}\n\n## What changed in sample\n${changes}\n\n## How to check it\n${settingsNote}${checks}`,
      chart });
    setError('');
    setNotice('Review the draft and download the chart before posting.');
  }

  return <div className="grid gap-3">
    {error ? <Callout tone="danger">{error}</Callout> : null}
    {notice ? <p role="status" className="text-xs text-md">{notice}</p> : null}
    <Card flat className="grid gap-2 p-3">
      <h3 className="font-semibold">Draft with AI</h3>
      <Field label="Quant research topic"><Input value={topic} maxLength={160} onChange={(e) => setTopic(e.target.value)} placeholder="Example: How to detect leakage in a BRAIN backtest" /></Field>
      <Field label="Notes for this post"><Textarea rows={3} maxLength={2000} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="Your angle, reproducible steps, or a question you want the post to explore" /></Field>
      <Field label="Public sources (optional, one URL per line)"><Textarea rows={2} value={urls} onChange={(e) => setUrls(e.target.value)} /></Field>
      <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={useComparison} disabled={!useComparison && trials.length < 2} onChange={(e) => setUseComparison(e.target.checked)} /> Include the comparison selected below</label>
      <p className="text-xs text-md">The configured text provider receives the notes, excerpts from the supplied links, and any comparison you select.</p>
      <Button size="sm" variant="accent" loading={busy} disabled={!topic.trim() || (useComparison && (!original || !variant || original.id === variant.id))} onClick={() => void generate()}>Generate and save draft</Button>
    </Card>
    <Card flat className="grid min-w-0 gap-2 p-3">
      <h3 className="font-semibold">Turn a comparison into a tip</h3>
      {trials.length > 1 ? <>
        <p className="truncate text-xs text-md" title={research?.hypothesis.title}>{research?.hypothesis.title}</p>
        <div className="grid grid-cols-2 gap-2">
          {([[originalId, setOriginalId, 'Baseline'], [variantId, setVariantId, 'Variant']] as const).map(([id, setId, label]) =>
            <Field key={label} label={label}><NativeSelect value={id} onChange={(e) => setId(e.target.value)} disabled={busy}>
              <option value="">Select a completed run</option>
              {trials.map((trial) => <option key={trial.id} value={trial.id}>{trial.label ?? trial.alphaId} · S {fmt(trial.sharpe!, 0)}</option>)}
            </NativeSelect></Field>)}
        </div>
        <Field label="What did you learn?"><Textarea rows={2} maxLength={500} value={lesson} onChange={(e) => setLesson(e.target.value)} placeholder="Describe the change you would share and when it helped." /></Field>
        <Button size="sm" variant="outline" className="justify-self-start" disabled={busy || !original || !variant || original.alphaId === variant.alphaId || !lesson.trim()} onClick={buildTip}>Draft from comparison</Button>
      </> : <p className="text-xs text-md">Open a hypothesis with two completed runs and saved Sharpe, fitness and turnover to draft a comparison.</p>}
    </Card>
    <Field label="Saved drafts">
      <NativeSelect disabled={busy} value={draft.id} onChange={(event) => {
        setDraft(drafts.find((entry) => entry.id === event.target.value) ?? EMPTY);
        setEvidence(undefined);
        setConfirmDelete(false);
      }}>
        <option value="">New draft</option>
        {drafts.map((entry) => <option key={entry.id} value={entry.id}>{entry.title}{entry.publishedAt ? ' · Published' : ''}</option>)}
      </NativeSelect>
    </Field>
    {draft.id ? <Button size="sm" className="justify-self-start" variant="ghost" onClick={() => { setDraft(EMPTY); setEvidence(undefined); setConfirmDelete(false); }}>New draft</Button> : null}
    <Field label="Post type">
      <NativeSelect value={draft.kind} disabled={busy || Boolean(draft.publishedAt)} onChange={(event) => setDraft({ ...draft, kind: event.target.value as CommunityKind })}>
        {Object.keys(TEMPLATES).map((kind) => <option key={kind} value={kind}>{kind[0].toUpperCase() + kind.slice(1)}</option>)}
      </NativeSelect>
    </Field>
    <Field label="Title"><Input value={draft.title} maxLength={160} disabled={busy || Boolean(draft.publishedAt)} onChange={(event) => setDraft({ ...draft, title: event.target.value })} /></Field>
    <Field label="Post"><Textarea value={draft.body} maxLength={20_000} rows={10} disabled={busy || Boolean(draft.publishedAt)} onChange={(event) => setDraft({ ...draft, body: event.target.value })} /></Field>
    {draft.chart ? <Card flat className="grid gap-2 p-2">
      <h3 className="text-sm font-semibold">Chart attachment</h3>
      <div className="grid grid-cols-3 gap-2 text-xs">{METRICS.map((name, i) => <div key={name}><p className="text-md">{name}</p><p>{fmt(draft.chart!.original[i], i)} → {fmt(draft.chart!.variant[i], i)}</p></div>)}</div>
      {preview ? <><img src={preview} alt="Baseline and variant in-sample Sharpe, fitness and turnover" className="w-full" />
        <a className="text-sm underline" href={preview} download="pitwall-community-comparison.png">Download comparison PNG</a></> : null}
    </Card> : null}
    {draft.chartBrief ? <details className="rounded border border-border p-2">
      <summary className="cursor-pointer text-sm font-semibold">Chart design brief</summary>
      <p className="my-2 whitespace-pre-wrap text-xs text-md">{draft.chartBrief}</p>
      <Button size="sm" variant="outline" onClick={() => void navigator.clipboard.writeText(draft.chartBrief!).then(() => setNotice('Chart brief copied'), () => setError('Could not copy the chart brief'))}>Copy chart brief</Button>
    </details> : null}
    <div className="flex flex-wrap gap-2">
      <Button size="sm" variant="outline" disabled={busy || !!draft.body.trim()} onClick={() => setDraft({ ...draft, body: TEMPLATES[draft.kind] })}>Insert outline</Button>
      <Button size="sm" variant="accent" loading={busy} disabled={busy || Boolean(draft.publishedAt) || !draft.title.trim() || !draft.body.trim()}
        onClick={() => void edit({ type: 'save', id: draft.id || null, kind: draft.kind, title: draft.title, body: draft.body, evidence, chart: draft.chart, chartBrief: draft.chartBrief })}>Save draft</Button>
      <Button size="sm" variant="outline" disabled={!canCopy} title={canCopy ? undefined : 'Save to check for duplicate drafts before copying'} onClick={() => {
        navigator.clipboard.writeText(`${draft.title}\n\n${draft.body}`).then(() => setNotice('Draft copied'))
          .catch(() => setError('Could not copy the draft'));
      }}>Copy for Community</Button>
      <Button size="sm" variant="outline" onClick={() => void api.openCommunity().catch((error) => setError(errorMessage(error)))}>Open BRAIN Community</Button>
      {draft.id && !draft.publishedAt ? <Button size="sm" variant="outline" disabled={busy || !canCopy} onClick={() => void edit({ type: 'markPublished', id: draft.id })}>Mark as published</Button> : null}
      {draft.id && !draft.publishedAt ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => {
        if (confirmDelete) void edit({ type: 'delete', id: draft.id });
        else setConfirmDelete(true);
      }}>{confirmDelete ? 'Confirm delete draft' : 'Delete'}</Button> : null}
    </div>
  </div>;
}
