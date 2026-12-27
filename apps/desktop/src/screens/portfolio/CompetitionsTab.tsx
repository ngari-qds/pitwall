import { lazy, Suspense, useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, Field, Input, Skeleton } from '@pitwall/ui';
import { ArrowLeft, ArrowRight, CalendarDays, ChartNoAxesCombined, RefreshCw, Trophy } from 'lucide-react';
import { api, errorMessage, type BrainCompetition } from '../../ipc';
import { AqpMonthly } from './AqpMonthly';
import { SubmitReview } from '../race/SubmitReview';

const SpcBench = lazy(() => import('../workbench/SpcBench').then(({ SpcBench }) => ({ default: SpcBench })));
const date = (value: string | null) => {
  const time = value ? new Date(value) : null;
  return time && Number.isFinite(time.getTime()) ? new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(time) : null;
};
const isSpc = (event: BrainCompetition) => /^spc(?:$|[-_\d])/i.test(event.id) || /systematic prediction(s)? challenge/i.test(event.name);

function acceptsAlpha(event: BrainCompetition) {
  return event.status === 'ACCEPTED' && event.scoring === 'PERFORMANCE'
    && event.submissions === false && event.teamBased === false;
}

export function CompetitionsTab({ version }: { version: number }) {
  const [events, setEvents] = useState<BrainCompetition[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refresh, setRefresh] = useState(0);
  const [loading, setLoading] = useState(true);
  const [spc, setSpc] = useState(false);
  const [review, setReview] = useState<{ event: BrainCompetition; alphaId: string } | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [alphaId, setAlphaId] = useState('');

  useEffect(() => {
    let current = true;
    setLoading(true);
    setError(null);
    api.activeCompetitions()
      .then((result) => { if (current) setEvents(result); })
      .catch((err) => { if (current) setError(errorMessage(err)); })
      .finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [refresh, version]);

  if (spc) return <div className="flex h-full min-h-0 flex-col gap-3 text-hi">
    <header className="flex shrink-0 flex-wrap items-center gap-3 border-b border-border pb-3">
      <Button size="sm" variant="outline" onClick={() => setSpc(false)}><ArrowLeft className="h-4 w-4" aria-hidden="true" /> Competitions</Button>
      <h2 className="text-xl font-semibold text-hi">Systematic Prediction Challenge</h2>
    </header>
    <div className="min-h-0 flex-1 overflow-y-auto"><Suspense fallback={<Skeleton className="h-36" />}><SpcBench competition /></Suspense></div>
  </div>;

  const alphaEvents = events?.filter((event) => !isSpc(event));
  const spcEvent = events?.find(isSpc);
  const spcCloses = date(spcEvent?.endDate ?? null);
  return (
    <div className="h-full overflow-y-auto pr-1 text-hi">
      <div className="grid content-start gap-3 pb-3">
      <Card flat padded={false} className="grid gap-3 border-accent/40 p-3 sm:grid-cols-[auto_minmax(0,1fr)_auto] sm:items-center">
        <div className="grid h-11 w-11 place-items-center border border-accent/35 bg-accent/10 text-accent-ink"><ChartNoAxesCombined className="h-5 w-5" aria-hidden="true" /></div>
        <div className="min-w-0">
          <h2 className="text-xl font-semibold text-hi">Systematic Prediction Challenge</h2>
          <p className="mt-1 text-sm text-md">Create a prompt, validate its sample output, and review the entry and weight before sending it to BRAIN.</p>
          {spcCloses ? <p className="mt-2 text-sm text-md">Closes {spcCloses}</p> : null}
        </div>
        <Button variant="accent" onClick={() => setSpc(true)}>Open SPC <ArrowRight className="h-4 w-4" aria-hidden="true" /></Button>
      </Card>
      <section className="grid items-start gap-3 xl:grid-cols-2" aria-labelledby="alpha-competitions-heading">
        <div className="col-span-full flex flex-wrap items-center justify-between gap-3">
          <h2 id="alpha-competitions-heading" className="text-lg font-semibold text-hi">Alpha competitions</h2>
          <Button size="sm" variant="outline" loading={loading} disabled={loading} onClick={() => setRefresh((n) => n + 1)}><RefreshCw className="h-4 w-4" aria-hidden="true" /> Refresh events</Button>
        </div>
        {error ? <Callout role="alert" tone="danger" className="col-span-full">{error}</Callout> : null}
        {!events && loading ? <Skeleton className="col-span-full h-28" /> : null}
        {alphaEvents?.length === 0 ? <p className="col-span-full border border-border p-3 text-sm text-md">BRAIN returned no active Alpha competitions for this account.</p> : null}
        {alphaEvents?.map((event) => {
          const closes = date(event.endDate);
          const isAqp = /^AQP\d{6}$/.test(event.id) && acceptsAlpha(event);
          return <Card flat key={event.id} className={`p-3 text-hi ${isAqp ? 'col-span-full' : ''}`}>
          <div className="flex items-start gap-3">
            <span className="mt-0.5 grid h-8 w-8 shrink-0 place-items-center bg-s2 text-accent-ink"><Trophy className="h-4 w-4" aria-hidden="true" /></span>
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <h3 className="text-lg font-semibold leading-snug text-hi">{event.name}</h3>
                {event.status ? <Badge variant={event.status === 'ACCEPTED' ? 'success' : 'neutral'}>{event.status === 'ACCEPTED' ? 'Joined' : event.status}</Badge> : null}
              </div>
              {closes ? <p className="mt-1 flex items-center gap-1.5 text-sm text-md"><CalendarDays className="h-4 w-4" aria-hidden="true" /> Closes {closes}</p> : null}
          {isAqp ? <AqpMonthly eventId={event.id} /> : acceptsAlpha(event) ? (
            editing === event.id ? (
              <form className="mt-3 flex flex-wrap items-end gap-2" onSubmit={(e) => {
                e.preventDefault();
                if (alphaId.trim()) setReview({ event, alphaId: alphaId.trim() });
              }}>
                <Field label="Alpha ID">
                  <Input value={alphaId} onChange={(e) => setAlphaId(e.target.value)} required />
                </Field>
                <Button type="submit" size="sm" variant="accent" disabled={!alphaId.trim()}>Review Alpha</Button>
              </form>
            ) : (
              <Button className="mt-3" size="sm" variant="outline" onClick={() => {
                setEditing(event.id); setAlphaId(''); setReview(null);
              }}>Review an Alpha for this competition</Button>
            )
          ) : <p className="mt-2 text-sm text-md">Check this event in BRAIN for entry instructions and registration.</p>}
            </div>
          </div>
        </Card>; })}
      </section>
      {review ? <SubmitReview key={`${review.event.id}:${review.alphaId}`} alphaId={review.alphaId}
        competition={review.event} onClose={() => setReview(null)} /> : null}
      </div>
    </div>
  );
}
