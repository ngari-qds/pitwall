import { useEffect, useState } from 'react';
import { Button, Field, Input, NativeSelect, Textarea } from '@pitwall/ui';
import toast from '../../lib/toast';
import { api, errorMessage, type CommunityDraft, type CommunityEdit, type CommunityKind } from '../../ipc';

const TEMPLATES: Record<CommunityKind, string> = {
  question: 'What I am trying to understand\n\nWhat I have already tried\n\nThe specific question',
  tip: 'When this helps\n\nThe steps\n\nHow to check the result',
  idea: 'Research question\n\nWhy it might work\n\nHow to test it',
  discussion: 'Topic\n\nRelevant evidence\n\nOpen questions',
  feedback: 'Current behavior\n\nExpected behavior\n\nImpact and suggested change',
};
const EMPTY = { id: '', kind: 'question' as CommunityKind, title: '', body: '', updatedAt: 0 };

export function CommunityNotes() {
  const [drafts, setDrafts] = useState<CommunityDraft[]>([]);
  const [draft, setDraft] = useState<CommunityDraft>(EMPTY);
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  useEffect(() => {
    let active = true;
    api.communityDrafts().then((result) => { if (active) setDrafts(result); })
      .catch((error) => { if (active) toast.error(errorMessage(error)); });
    return () => { active = false; };
  }, []);

  async function edit(op: CommunityEdit) {
    setBusy(true);
    try {
      const next = await api.communityDrafts(op);
      setDrafts(next);
      setDraft(op.type === 'save' ? next[0] : EMPTY);
      setConfirmDelete(false);
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  return <div className="grid gap-3">
    <Field label="Saved drafts">
      <NativeSelect disabled={busy} value={draft.id} onChange={(event) => {
        setDraft(drafts.find((entry) => entry.id === event.target.value) ?? EMPTY);
        setConfirmDelete(false);
      }}>
        <option value="">New draft</option>
        {drafts.map((entry) => <option key={entry.id} value={entry.id}>{entry.title}</option>)}
      </NativeSelect>
    </Field>
    {draft.id ? <Button size="sm" className="justify-self-start" variant="ghost" onClick={() => { setDraft(EMPTY); setConfirmDelete(false); }}>New draft</Button> : null}
    <Field label="Post type">
      <NativeSelect value={draft.kind} disabled={busy} onChange={(event) => setDraft({ ...draft, kind: event.target.value as CommunityKind })}>
        {Object.keys(TEMPLATES).map((kind) => <option key={kind} value={kind}>{kind[0].toUpperCase() + kind.slice(1)}</option>)}
      </NativeSelect>
    </Field>
    <Field label="Title"><Input value={draft.title} maxLength={160} disabled={busy} onChange={(event) => setDraft({ ...draft, title: event.target.value })} /></Field>
    <Field label="Post"><Textarea value={draft.body} maxLength={20_000} rows={10} disabled={busy} onChange={(event) => setDraft({ ...draft, body: event.target.value })} /></Field>
    <div className="flex flex-wrap gap-2">
      <Button size="sm" variant="outline" disabled={busy || !!draft.body.trim()} onClick={() => setDraft({ ...draft, body: TEMPLATES[draft.kind] })}>Insert outline</Button>
      <Button size="sm" variant="accent" loading={busy} disabled={busy || !draft.title.trim() || !draft.body.trim()}
        onClick={() => void edit({ type: 'save', id: draft.id || null, kind: draft.kind, title: draft.title, body: draft.body })}>Save draft</Button>
      <Button size="sm" variant="outline" disabled={!draft.body.trim()} onClick={() => {
        navigator.clipboard.writeText(`${draft.title}\n\n${draft.body}`).then(() => toast.success('Draft copied'))
          .catch(() => toast.error('Could not copy the draft'));
      }}>Copy for Community</Button>
      <Button size="sm" variant="outline" onClick={() => void api.openCommunity().catch((error) => toast.error(errorMessage(error)))}>Open BRAIN Community</Button>
      {draft.id ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => {
        if (confirmDelete) void edit({ type: 'delete', id: draft.id });
        else setConfirmDelete(true);
      }}>{confirmDelete ? 'Confirm delete draft' : 'Delete'}</Button> : null}
    </div>
  </div>;
}
