import { useState } from 'react';
import { Button, cn } from '@pitwall/ui';
import { ArrowLeft, ArrowRight, Check, Route } from 'lucide-react';
import { Drawer } from './Drawer';
import { SCREENS, type Screen } from './AppBar';
import { isEnabled } from '../lib/features';

const steps: { screen: Screen; goal: string; tasks: string[] }[] = [
  { screen: 'home', goal: 'Check what your account can run today.', tasks: ['Review data readiness, simulation quota, and active slots.', 'Use the dashboard to open the jobs and portfolio scopes that need attention.'] },
  { screen: 'data', goal: 'Prepare a catalog for each scope you plan to research.', tasks: ['Sync account access, then fetch a region, delay, and universe in Scopes.', 'Browse Datasets, Search fields, Untapped fields, and Operators. Check Changes after a sync, or import and export through Transfer.'] },
  { screen: 'workbench', goal: 'Generate a testable expression and inspect its results.', tasks: ['Use Regular Alpha to edit and simulate, Invent to generate candidates, Templates for controlled field assignment, and Python Alpha for programmatic expressions.', 'Use Decorrelate on a seed alpha, Harvest to check candidates, and SuperAlpha to build and count selections before generating combos.', ...(isEnabled('ladder') ? ['Use Ladder to rank trusted results and wrap promising expressions.'] : []), 'Use SPC Prompts to draft, run, and validate research output for the competition.'] },
  { screen: 'missions', goal: 'Turn a research question into a bounded campaign.', tasks: ['Define the scope, candidate sources, budget, and gates. Use Coverage and What Worked to choose where to spend simulations.', 'Set regions and data bounds in Autopilot. Research agents and Crew Room offer optional AI assistance. Use Review and Lessons & Archetypes to record decisions.'] },
  { screen: 'queue', goal: 'Manage jobs and reopen results after they finish.', tasks: ['Open a workspace and scope to see its individual jobs. Pause or stop supported jobs from their cards.', 'Use job Results for completed work and pending items. Open API or AI Activity to diagnose a request.'] },
  { screen: 'alphas', goal: 'Investigate results and keep a shortlist.', tasks: ['Filter the alpha record, then open a result to inspect metrics, checks, expression, and available PnL.', 'Compare shortlist candidates before taking them to portfolio planning.'] },
  { screen: 'research', goal: 'Keep evidence, experiments, and decisions together.', tasks: ['Record the hypothesis, then review trials, integrity checks, and the decision log.', 'Use Community Notes for reference and Web Research to read public sources or select a web-enabled model.'] },
  { screen: 'portfolio', goal: 'Evaluate and allocate within each region and delay.', tasks: ['Use Pyramids & Genius and Competitions to review opportunities, AQP, and SPC submissions.', 'Use Osmosis for allocation, Frontier and Power Pool for comparisons, and Plans, Pool Map, Combo Lab, and Process Control for follow-up.'] },
  { screen: 'settings', goal: 'Choose how Pitwall runs on this machine.', tasks: ['Review Session, Simulation limits, AI & Crew, and the enabled research Methods. The rule crew can run without an AI provider.', 'Set Alpha Tag, Rulebook, and Notifications. Use Data & Backups, Updates, and Appearance to manage the installation.'] },
];

export function ResearchRoadmap({ onClose, onNavigate }: { onClose: () => void; onNavigate: (screen: Screen) => void }) {
  const [index, setIndex] = useState(0);
  const step = steps[index];
  const workspace = SCREENS.find((screen) => screen.id === step.screen)!;

  return <Drawer open wide title="Pitwall roadmap" onClose={onClose} footer={
    <div className="flex flex-wrap items-center gap-2">
      <Button variant="ghost" size="sm" onClick={onClose}>Skip guide</Button>
      <span className="flex-1" />
      <Button variant="outline" size="sm" disabled={index === 0} onClick={() => setIndex(index - 1)}><ArrowLeft className="h-4 w-4" /> Back</Button>
      <Button variant="accent" size="sm" onClick={() => index < steps.length - 1 ? setIndex(index + 1) : onClose()}>
        {index < steps.length - 1 ? <>Next <ArrowRight className="h-4 w-4" /></> : <>Finish <Check className="h-4 w-4" /></>}
      </Button>
    </div>
  }>
    <div className="grid gap-4 p-1">
      <ol className="grid grid-cols-3 gap-1 sm:grid-cols-5" aria-label="Roadmap workspaces">
        {steps.map(({ screen }, i) => {
          const { icon: Icon, label } = SCREENS.find((entry) => entry.id === screen)!;
          return <li key={screen}>
            <button type="button" aria-current={index === i ? 'step' : undefined} onClick={() => setIndex(i)} className={cn('ah-focus-ring flex h-full w-full items-center gap-1.5 rounded-sm border px-2 py-1.5 text-left text-xs', index === i ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}>
              <Icon className="h-4 w-4 shrink-0" />{label}
            </button>
          </li>;
        })}
      </ol>
      <div className="h-1 bg-s2" role="progressbar" aria-label="Guide progress" aria-valuemin={0} aria-valuemax={steps.length} aria-valuenow={index + 1}>
        <div className="h-full bg-accent-solid motion-safe:transition-[width]" style={{ width: `${100 * (index + 1) / steps.length}%` }} />
      </div>
      <section key={step.screen} className="grid gap-3 border border-border bg-s2 p-4 motion-safe:animate-[ah-fade-in_180ms_ease-out]">
        <div className="flex items-center gap-3">
          <div className="grid aspect-square w-16 shrink-0 rotate-[-4deg] place-items-center rounded-xl border border-dashed border-accent/60 text-accent-ink" aria-hidden="true">
            <workspace.icon className="h-7 w-7" />
          </div>
          <div className="grid gap-1">
            <h3 className="font-display text-xl text-hi">{workspace.label}</h3>
            <p className="text-sm text-md">{step.goal}</p>
          </div>
        </div>
        <ul className="grid gap-2 border-l border-dashed border-border-hi pl-3 text-sm text-md">
          {step.tasks.map((task) => <li key={task} className="flex gap-2"><Route className="mt-0.5 h-4 w-4 shrink-0 text-accent-ink" />{task}</li>)}
        </ul>
        <Button size="sm" variant="outline" className="justify-self-start" onClick={() => { onNavigate(step.screen); onClose(); }}>Open {workspace.label}</Button>
      </section>
    </div>
  </Drawer>;
}
