import { useState } from 'react';
import { Button, Card, Field, Input, SectionHeading, StepNav, Stepper, Textarea, useStep } from '@pitwall/ui';
import { Lightbulb } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage } from '../../ipc';
import { EMPTY_DRAFT } from '../../lib/hypothesis';
import type { Screen } from '../../components/AppBar';
import { StartPanel } from './StartPanel';
import { FirstSimulation } from './FirstSimulation';

const STEPS = ['idea', 'first', 'start'];

/**
 * The first run, in three steps you can skip: write down a first idea as a hypothesis, run a first
 * simulation with each part explained, then fetch your data and let the autopilot start. Finishing
 * (or skipping) shows the Pit Wall; the hypothesis stays in Research.
 */
export function Welcome({ onDone, onNavigate }: { onDone: () => void; onNavigate: (s: Screen) => void }) {
  const [step, setStep] = useStep('welcome', STEPS);
  const [title, setTitle] = useState('');
  const [idea, setIdea] = useState('');
  const [mechanism, setMechanism] = useState('');
  const [created, setCreated] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function finish() {
    setBusy(true);
    try {
      await api.onboardingFinish();
      onDone();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function createIdea() {
    setBusy(true);
    try {
      const h = await api.ledgerCreate({ ...EMPTY_DRAFT, title: title.trim(), idea: idea.trim(), mechanism: mechanism.trim() });
      setCreated(h.hypothesis.title);
      toast.success('Saved as a draft hypothesis in Research: add its data, sign and budget, then seal it before testing');
      setStep('first');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card className="p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <SectionHeading as="h3" title="Welcome to Pitwall" eyebrow="Three steps, each one optional; everything here can be done later too" className="[&_h3]:text-2xl [&_.ah-accent-rule]:mb-3" />
        <Button size="sm" variant="ghost" loading={busy} onClick={finish}>
          Skip the welcome
        </Button>
      </div>
      <Stepper
        steps={[
          { id: 'idea', title: 'A first idea', summary: created ?? 'a hypothesis to test', done: !!created },
          { id: 'first', title: 'A first simulation', summary: 'each part explained' },
          { id: 'start', title: 'Let it run', summary: 'your data, then the autopilot' },
        ]}
        current={step}
        onChange={setStep}
      >
        {step === 'idea' ? (
          <div className="grid gap-3">
            <p className="flex max-w-3xl items-start gap-2 text-sm text-md">
              <Lightbulb className="mt-0.5 h-4 w-4 shrink-0 text-accent-ink" aria-hidden="true" />
              <span>Research in Pitwall starts from a hypothesis written before testing: what you expect, and why the effect should exist. Write one down now; Research keeps it as a draft until you add its data, sign and budget and seal it.</span>
            </p>
            <div className="grid max-w-3xl gap-3 md:grid-cols-2">
              <Field label="Title">
                <Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Overreaction to volume bursts reverts" />
              </Field>
              <Field label="The idea">
                <Input value={idea} onChange={(e) => setIdea(e.target.value)} placeholder="Stocks with a sudden volume burst give back part of the move within a week" />
              </Field>
              <Field label="Why it should exist (mechanism)" className="md:col-span-2">
                <Textarea rows={2} value={mechanism} onChange={(e) => setMechanism(e.target.value)} placeholder="Liquidity providers absorb forced trades and are paid for it as prices revert" />
              </Field>
            </div>
            <StepNav onNext={() => setStep('first')} nextLabel="Skip this">
              <Button size="sm" variant="accent" loading={busy} disabled={!title.trim()} onClick={createIdea}>
                Save the hypothesis
              </Button>
            </StepNav>
          </div>
        ) : null}
        {step === 'first' ? (
          <div className="grid gap-3">
            <FirstSimulation />
            <StepNav onBack={() => setStep('idea')} onNext={() => setStep('start')} nextLabel="Next" />
          </div>
        ) : null}
        {step === 'start' ? (
          <div className="grid gap-3">
            <StartPanel onNavigate={onNavigate} />
            <StepNav onBack={() => setStep('first')}>
              <Button size="sm" variant="accent" loading={busy} onClick={finish}>
                Done: show the Pit Wall
              </Button>
            </StepNav>
          </div>
        ) : null}
      </Stepper>
    </Card>
  );
}
