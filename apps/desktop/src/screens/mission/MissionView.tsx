import { useState } from 'react';
import { Badge, Button, Card, Input, Progress, SectionHeading, Tabs } from '@pitwall/ui';
import { Pause, Pencil, Play, Square, Trash2 } from 'lucide-react';
import type { CampaignCard, JournalEntry, MissionAction, MissionDetail } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { CrewRoom } from './CrewRoom';
import { FunnelBars, StatusBadge, actorLabel, fmtTime } from './shared';

type ViewTab = 'campaigns' | 'room' | 'journal';

/** A started mission: progress, controls, and its campaigns, crew room and journal as tabs. */
export function MissionView({
  detail,
  busy,
  onAction,
  onCampaignAction,
  onOpenCampaign,
  onNote,
  onEditNote,
  onDeleteNote,
  onDecide,
}: {
  detail: MissionDetail;
  busy: boolean;
  onAction: (a: MissionAction) => void;
  onCampaignAction: (id: string, a: MissionAction) => void;
  onOpenCampaign: (id: string) => void;
  onNote: (text: string) => Promise<void>;
  onEditNote: (id: number, text: string) => Promise<void>;
  onDeleteNote: (id: number) => Promise<void>;
  onDecide: (id: number, approve: boolean) => Promise<void>;
}) {
  const m = detail.mission;
  const campaigns = detail.campaigns.map(({ campaign }) => campaign.status);
  const settledStop = campaigns.includes('stopped') && !campaigns.some((status) => ['draft', 'running', 'paused'].includes(status));
  const status = settledStop && (m.status === 'running' || m.status === 'paused') ? 'stopped' : m.status;
  const [tab, setTab] = useState<ViewTab>('campaigns');
  const used = detail.campaigns.reduce((s, c) => s + c.campaign.simsUsed, 0);
  const budget = detail.campaigns.reduce((s, c) => s + c.budget, 0);
  const summary = detail.journal.find((j) => j.kind === 'summary');
  return (
    <div className="grid gap-5">
      <Card className="p-6">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <StatusBadge status={status} />
              <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">planned by {m.planner}</span>
            </div>
            <h2 className="mt-2 font-display text-2xl uppercase tracking-wide text-hi">{detail.plan.title}</h2>
            {m.intent ? <p className="mt-1 text-xs text-lo">You asked: “{m.intent}”</p> : null}
          </div>
          <div className="flex flex-wrap gap-2">
            {status === 'running' ? <Button variant="outline" disabled={busy} onClick={() => onAction('pause')}><Pause className="h-4 w-4" aria-hidden="true" /> Pause</Button> : null}
            {status === 'paused' ? <Button variant="accent" disabled={busy} onClick={() => onAction('resume')}><Play className="h-4 w-4" aria-hidden="true" /> Resume</Button> : null}
            {status === 'running' || status === 'paused' ? <Button variant="outline" disabled={busy} onClick={() => onAction('stop')} title="Cancels pending simulations. Simulations already with BRAIN can finish."><Square className="h-4 w-4" aria-hidden="true" /> Stop</Button> : null}
            {/* One click: a mission still going is stopped first, then moved to the trash. */}
            <Button variant="danger" disabled={busy} onClick={() => onAction('delete')} title={status === 'running' || status === 'paused' ? 'Stops the mission and moves it to Trash' : undefined}><Trash2 className="h-4 w-4" aria-hidden="true" /> Move to Trash</Button>
          </div>
        </div>
        <Progress className="mt-5" value={budget ? (used / budget) * 100 : 0} label={`${fmtInt(used)} of ${fmtInt(budget)} simulations`} />
        {summary ? (
          <div className="mt-5 border-l-2 border-accent pl-4">
            <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-accent-ink">Team Principal · {actorLabel(summary.actor)}</p>
            <p className="mt-1 whitespace-pre-wrap text-sm leading-relaxed text-md">{summary.message}</p>
          </div>
        ) : null}
      </Card>

      <Tabs<ViewTab>
        label="Mission"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'campaigns', label: 'Campaigns', badge: <Badge variant="neutral">{detail.campaigns.length}</Badge> },
          { value: 'room', label: 'Crew room' },
          { value: 'journal', label: 'Journal', badge: <Badge variant="neutral">{detail.journal.length}</Badge> },
        ]}
      />
      {tab === 'campaigns' ? (
        <div className="grid gap-5 2xl:grid-cols-2">
          {detail.campaigns.map((c) => (
            <CampaignPanel key={c.campaign.id} card={c} busy={busy} onAction={(a) => onCampaignAction(c.campaign.id, a)} onOpen={() => onOpenCampaign(c.campaign.id)} />
          ))}
        </div>
      ) : null}
      {tab === 'room' ? (
        <Card className="p-5">
          <CrewRoom thread={m.id} />
        </Card>
      ) : null}
      {tab === 'journal' ? <Journal entries={detail.journal} onNote={onNote} onEdit={onEditNote} onDelete={onDeleteNote} onDecide={onDecide} /> : null}
    </div>
  );
}

function CampaignPanel({ card, busy, onAction, onOpen }: { card: CampaignCard; busy: boolean; onAction: (a: MissionAction) => void; onOpen: () => void }) {
  const c = card.campaign;
  const pct = card.budget ? (c.simsUsed / card.budget) * 100 : 0;
  const waiting = card.task?.state === 'waiting' ? card.task.waitReason : null;
  return (
    <Card className="p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <button type="button" className="text-left font-display text-lg uppercase tracking-wide text-hi hover:text-accent-ink" onClick={onOpen}>{c.name}</button>
          <p className="mt-0.5 text-xs text-lo">{c.objective}</p>
        </div>
        <div className="flex items-center gap-2">
          {waiting ? <Badge variant="gold">waits: {waiting}</Badge> : null}
          <StatusBadge status={c.status} />
        </div>
      </div>
      <Progress className="mt-4" value={pct} label={`${fmtInt(c.simsUsed)} / ${fmtInt(card.budget)} simulations · ${c.waves} waves`} />
      {card.task?.progress.message ? <p className="mt-2 text-xs text-md">{card.task.progress.message}</p> : null}
      <FunnelBars className="mt-4" funnel={card.funnel} rejections={card.rejections} />
      {card.rejections.length ? (
        <p className="mt-3 text-xs text-lo">
          Rejected at: {card.rejections.slice(0, 6).map(([g, n]) => `${g} ${n}`).join(' · ')}
        </p>
      ) : null}
      {c.stopReason ? <p className="mt-2 text-xs text-md">Stopped: {c.stopReason}</p> : null}
      <div className="mt-4 flex flex-wrap gap-2">
        <Button size="sm" variant="outline" onClick={onOpen}>Candidates and trail</Button>
        {c.status === 'running' ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction('pause')}>Pause</Button> : null}
        {c.status === 'paused' ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction('resume')}>Resume</Button> : null}
        {c.status === 'running' || c.status === 'paused' ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => onAction('stop')}>Stop</Button> : null}
      </div>
    </Card>
  );
}

const KIND_TONE: Record<string, string> = {
  plan: 'text-accent-ink',
  wave: 'text-md',
  shortlist: 'text-success-ink',
  refine: 'text-accent-ink',
  error: 'text-danger-ink',
  summary: 'text-accent-ink',
  note: 'text-gold-ink',
  proposal: 'text-gold-ink',
  agent: 'text-gold-ink',
};

export function Journal({ entries, onNote, onEdit, onDelete, onDecide }: { entries: JournalEntry[]; onNote: (text: string) => Promise<void>; onEdit: (id: number, text: string) => Promise<void>; onDelete: (id: number) => Promise<void>; onDecide?: (id: number, approve: boolean) => Promise<void> }) {
  const decided = new Set(entries.filter((j) => j.kind.startsWith('proposal-')).map((j) => (j.data as { proposal?: number } | null)?.proposal));
  const [text, setText] = useState('');
  const [editing, setEditing] = useState<{ id: number; text: string } | null>(null);
  const [limit, setLimit] = useState(40);
  return (
    <Card className="p-6">
      <SectionHeading as="h3" title="Journal" eyebrow="Every decision with who made it and why; your notes are editable" className="[&_h3]:text-2xl" />
      <form
        className="mt-4 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) onNote(text).then(() => setText(''));
        }}
      >
        <Input value={text} onChange={(e) => setText(e.target.value)} placeholder="Add a note (an observation, an idea for the next mission…)" aria-label="New note" />
        <Button type="submit" variant="outline" disabled={!text.trim()}>Add</Button>
      </form>
      <ol className="mt-4 grid gap-2">
        {entries.slice(0, limit).map((j) => (
          <li key={j.id} className="grid grid-cols-[6.5rem_5.5rem_1fr] gap-3 border-b border-border/60 pb-2 text-sm">
            <span className="font-data text-xs text-lo">{fmtTime(j.at)}</span>
            <span className={`font-body text-[10px] font-semibold uppercase tracking-widest ${KIND_TONE[j.kind] ?? 'text-md'}`}>{j.kind}</span>
            <div className="min-w-0">
              {editing?.id === j.id ? (
                <form
                  className="flex gap-2"
                  onSubmit={(e) => {
                    e.preventDefault();
                    onEdit(j.id, editing.text).then(() => setEditing(null));
                  }}
                >
                  <Input value={editing.text} onChange={(e) => setEditing({ id: j.id, text: e.target.value })} aria-label="Edit note" autoFocus />
                  <Button size="sm" type="submit" variant="outline">Save</Button>
                  <Button size="sm" variant="ghost" onClick={() => setEditing(null)}>Cancel</Button>
                </form>
              ) : (
                <>
                  <p className="whitespace-pre-wrap text-md">{j.message}</p>
                  {j.kind === 'proposal' && onDecide && !decided.has(j.id) ? (
                    <div className="mt-2 flex flex-wrap gap-2">
                      <Button size="sm" variant="accent" onClick={() => onDecide(j.id, true)}>Approve</Button>
                      <Button size="sm" variant="ghost" onClick={() => onDecide(j.id, false)}>Reject</Button>
                      <span className="self-center text-[11px] text-gold-ink">An outside agent proposes this; it runs only if you approve.</span>
                    </div>
                  ) : null}
                  <p className="mt-0.5 text-[11px] text-lo">
                    {actorLabel(j.actor)}
                    {j.editable ? (
                      <>
                        {' · '}
                        <button type="button" className="hover:text-hi" onClick={() => setEditing({ id: j.id, text: j.message })}><Pencil className="inline h-3 w-3" aria-hidden="true" /> edit</button>
                        {' · '}
                        <button type="button" className="hover:text-danger-ink" onClick={() => onDelete(j.id)}>delete</button>
                      </>
                    ) : null}
                  </p>
                </>
              )}
            </div>
          </li>
        ))}
      </ol>
      {entries.length > limit ? (
        <Button className="mt-3" size="sm" variant="ghost" onClick={() => setLimit(limit + 60)}>Show older entries</Button>
      ) : null}
    </Card>
  );
}
