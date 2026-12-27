import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Card, EmptyState, Input, NativeSelect } from '@pitwall/ui';
import { Send } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type CrewMessage, type ThreadView } from '../../ipc';
import { fmtTime } from './shared';
import { useScreenActive } from '../../lib/screenActive';

const ROLE_LABEL: Record<string, string> = {
  strategist: 'Strategist',
  engineer: 'Engineer',
  scrutineer: 'Scrutineer',
  analyst: 'Analyst',
  scribe: 'Scribe',
  librarian: 'Librarian',
  principal: 'Team Principal',
  you: 'You',
  all: 'everyone',
  system: 'System',
};

const ROLE_TONE: Record<string, 'accent' | 'gold' | 'fire' | 'success' | 'neutral'> = {
  principal: 'gold',
  strategist: 'accent',
  engineer: 'fire',
  you: 'success',
};

const KIND_LABEL: Record<CrewMessage['kind'], string> = {
  brief: 'brief',
  proposal: 'proposal',
  critique: 'critique',
  question: 'question',
  answer: 'answer',
  handoff: 'handoff',
  decision: 'decision',
  lesson: 'lesson',
  note: 'note',
  stop: 'stop',
};

/**
 * One thread of the crew's message board: who handed what to whom, critiques sent back, decisions,
 * and your notes, which reach the addressed role in its next brief.
 */
export function CrewRoom({ thread, maxHeight = '28rem' }: { thread: string; maxHeight?: string }) {
  const screenActive = useScreenActive();
  const [messages, setMessages] = useState<CrewMessage[] | null>(null);
  const [to, setTo] = useState('strategist');
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const end = useRef<HTMLDivElement | null>(null);

  const load = useCallback(() => {
    api.crewMessages(thread, 200).then(setMessages).catch(() => setMessages([]));
  }, [thread]);
  useEffect(() => {
    if (!screenActive) return;
    load();
    const id = setInterval(load, 4000);
    return () => clearInterval(id);
  }, [load, screenActive]);
  useEffect(() => {
    // Some WebViews return a promise from scrollIntoView. React expects no cleanup here.
    void end.current?.scrollIntoView({ block: 'nearest' });
  }, [messages?.length]);

  async function send() {
    if (!text.trim()) return;
    setBusy(true);
    try {
      setMessages(await api.crewNote({ thread, to, text }));
      setText('');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid gap-3">
      <div className="overflow-y-auto border border-border" style={{ maxHeight }}>
        {messages && messages.length === 0 ? <p className="p-4 text-sm text-lo">Nothing here yet. Plans, reviews, critiques and handoffs appear as the crew works.</p> : null}
        <ol className="grid">
          {(messages ?? []).map((m) => (
            <li key={m.id} className="border-b border-border/60 p-3 last:border-0">
              <div className="flex flex-wrap items-center gap-2 text-[11px]">
                <Badge variant={ROLE_TONE[m.fromRole] ?? 'neutral'}>{ROLE_LABEL[m.fromRole] ?? m.fromRole}</Badge>
                <span className="text-lo">→ {ROLE_LABEL[m.toRole] ?? m.toRole}</span>
                <span className={`font-body font-semibold uppercase tracking-widest ${m.kind === 'critique' || m.kind === 'stop' ? 'text-gold-ink' : 'text-lo'}`}>{KIND_LABEL[m.kind]}</span>
                {m.model ? <span className="font-data text-lo">{m.provider}:{m.model}</span> : null}
                <span className="ml-auto font-data text-lo">{fmtTime(m.createdAt)}</span>
              </div>
              <p className="mt-1 whitespace-pre-wrap text-sm text-md">{m.body}</p>
            </li>
          ))}
        </ol>
        <div ref={end} />
      </div>
      <form
        className="flex flex-wrap gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        <NativeSelect className="w-40" value={to} onChange={(e) => setTo(e.target.value)} aria-label="To">
          {['strategist', 'engineer', 'scrutineer', 'analyst', 'principal', 'all'].map((r) => <option key={r} value={r}>To {ROLE_LABEL[r]}</option>)}
        </NativeSelect>
        <Input className="min-w-[14rem] flex-1" value={text} onChange={(e) => setText(e.target.value)} placeholder="A note for the crew (it reaches them in their next brief)" aria-label="Note" />
        <Button type="submit" variant="outline" loading={busy} disabled={!text.trim()}><Send className="h-4 w-4" aria-hidden="true" /> Send</Button>
      </form>
    </div>
  );
}

/** Every thread on the board, newest first, and the selected one. */
export function CrewRoomPanel() {
  const screenActive = useScreenActive();
  const [threads, setThreads] = useState<ThreadView[]>([]);
  const [selected, setSelected] = useState<string>('global');
  const load = useCallback(() => {
    api.crewThreads().then(setThreads).catch(() => undefined);
  }, []);
  useEffect(() => {
    if (!screenActive) return;
    load();
    const id = setInterval(load, 6000);
    return () => clearInterval(id);
  }, [load, screenActive]);
  const current = threads.find((t) => t.thread === selected);
  return (
    <div className="grid items-start gap-5 xl:grid-cols-[20rem_minmax(0,1fr)]">
      <nav className="grid max-h-[70vh] gap-2 overflow-y-auto" aria-label="Threads">
        {threads.length === 0 ? <p className="text-sm text-lo">No conversations yet.</p> : null}
        {threads.map((t) => (
          <button key={t.thread} type="button" onClick={() => setSelected(t.thread)} className={`border p-3 text-left ${t.thread === selected ? 'border-accent bg-s1' : 'border-border hover:border-border-hi'}`}>
            <div className="flex items-center justify-between gap-2">
              <Badge variant={t.kind === 'autopilot' ? 'gold' : t.kind === 'mission' ? 'accent' : 'neutral'}>{t.kind}</Badge>
              <span className="font-data text-[11px] text-lo">{fmtTime(t.lastAt)}</span>
            </div>
            <p className="mt-1 truncate text-sm text-hi">{t.title}</p>
            <p className="text-[11px] text-lo">{t.messages} message(s)</p>
          </button>
        ))}
      </nav>
      {threads.length || selected === 'global' ? (
        <Card className="p-5">
          <p className="mb-3 text-sm text-hi">{current?.title ?? 'Everything (lessons, notes for every run)'}</p>
          <CrewRoom thread={selected} maxHeight="60vh" />
        </Card>
      ) : (
        <EmptyState title="The crew room" body="Missions, campaigns and autopilots post their briefs, reviews, critiques and handoffs here." />
      )}
    </div>
  );
}
