import { useCallback, useEffect, useState } from 'react';
import { Button, Callout, Field, Input, NativeSelect, Skeleton } from '@pitwall/ui';
import { FolderInput, Lightbulb } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type HypothesisCard, type LedgerTrial } from '../../ipc';
import { TrialsTable } from './TrialsTable';
import { ExperimentHistory } from '../../components/ExperimentHistory';

/**
 * Trials that ran without a hypothesis (quick Workbench tries, template runs outside a campaign).
 * When an idea grows out of them, file them under its hypothesis: they then count toward its
 * deflated Sharpe, which is the honest thing. Filing is permanent. Campaign trials are already
 * accounted for by their campaign and do not appear here.
 */
export function Unfiled({ cards, onFiled }: { cards: HypothesisCard[]; onFiled: (hypothesisId: string) => void }) {
  const [trials, setTrials] = useState<LedgerTrial[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [target, setTarget] = useState('');
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [hypoBusy, setHypoBusy] = useState(false);
  const [grouped, setGrouped] = useState(true);

  const load = useCallback(() => {
    api
      .ledgerUnfiled(500)
      .then(setTrials)
      .catch((e) => toast.error(errorMessage(e)));
  }, []);
  useEffect(() => { if (!grouped) load(); }, [grouped, load]);

  async function file() {
    setBusy(true);
    try {
      const n = await api.ledgerFile([...picked], target, reason.trim() || 'Grew into this idea');
      toast.success(`${n} trial${n === 1 ? '' : 's'} filed; they now count toward the hypothesis`);
      setPicked(new Set());
      load();
      onFiled(target);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  // Write a hypothesis for the picked potential alphas: the AI reads the first one's expression (a
  // structural starter when no AI is connected), creates the hypothesis, and files them all under it.
  async function writeHypothesis() {
    const ids = [...picked];
    const lead = trials?.find((t) => t.id === ids[0]);
    if (!lead) return;
    setHypoBusy(true);
    try {
      const r = await api.ledgerHypothesize(lead.expression, { sharpe: lead.sharpe, fitness: lead.fitness, turnover: lead.turnover, returns: lead.returns }, ids);
      toast.success(`Hypothesis “${r.view.hypothesis.title}” written ${r.fromAi ? 'by the Strategist' : 'as a starter'}; ${r.filed} trial${r.filed === 1 ? '' : 's'} filed${r.fromAi ? '' : ' — flesh it out in the ledger'}`);
      setPicked(new Set());
      load();
      onFiled(r.view.hypothesis.id);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setHypoBusy(false);
    }
  }

  const mode = <div className="flex gap-2">
    <Button size="sm" variant={grouped ? 'accent' : 'outline'} onClick={() => setGrouped(true)}>Experiment groups</Button>
    <Button size="sm" variant={grouped ? 'outline' : 'accent'} onClick={() => setGrouped(false)}>Individual trials</Button>
  </div>;
  if (grouped) return <div className="grid gap-3">{mode}<ExperimentHistory /></div>;
  if (!trials) return <div className="grid gap-3">{mode}<Skeleton className="h-40" /></div>;
  const pick = (id: string, on: boolean) =>
    setPicked((cur) => {
      const next = new Set(cur);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  return (
    <div className="grid gap-4">
      {mode}
      <Callout tone="accent">
        Filing counts these trials as tries of the hypothesis, so its deflated Sharpe reflects the whole search. It is permanent: a filed trial cannot be moved or unfiled.
      </Callout>
      <div className="grid items-end gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
        <Field label="File under">
          <NativeSelect value={target} onChange={(e) => setTarget(e.target.value)}>
            <option value="">Choose a hypothesis</option>
            {cards.map((c) => (
              <option key={c.hypothesis.id} value={c.hypothesis.id}>
                {c.hypothesis.title} · {c.hypothesis.status}
              </option>
            ))}
          </NativeSelect>
        </Field>
        <Field label="Why">
          <Input value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Grew into this idea" />
        </Field>
        <span className="flex gap-2">
          <Button variant="accent" loading={busy} disabled={!target || picked.size === 0} onClick={file}>
            <FolderInput className="h-4 w-4" aria-hidden="true" /> File {picked.size || ''}
          </Button>
          <Button variant="outline" loading={hypoBusy} disabled={picked.size === 0} onClick={writeHypothesis} title="Write a fresh hypothesis from the first picked potential alpha's expression (the AI when connected), and file the picked trials under it">
            <Lightbulb className="h-4 w-4" aria-hidden="true" /> Write hypothesis
          </Button>
        </span>
      </div>
      <TrialsTable trials={trials} picked={picked} onPick={pick} />
    </div>
  );
}
