// Browser preview of the research agents: one finished run with its sources, hypothesis,
// simulations and report, and runs you start here that move through the agents over a few
// seconds. The desktop app runs real agents, each as its own process.

import type { AgentRunStart, AgentRunsOverview, AgentStage, AgentView, Api, ResearchDetail, ResearchRun, ResearchRunView, ResearchStep, ResearchTrial } from './types';

type AgentRunsApi = Pick<Api, 'agentRuns' | 'agentRun' | 'agentRunStart' | 'agentRunStop' | 'agentRunDelete' | 'agentsRestart'>;

const STAGES: AgentStage[] = ['scout', 'strategist', 'engineer', 'analyst', 'scribe'];
const TITLES: Record<AgentStage, string> = { scout: 'Scout', strategist: 'Strategist', engineer: 'Engineer', analyst: 'Analyst', scribe: 'Scribe' };
const SEATS: Record<AgentStage, string> = { scout: 'librarian', strategist: 'strategist', engineer: 'engineer', analyst: 'analyst', scribe: 'scribe' };

const DAY = 86_400_000;
const t0 = Date.now() - 2 * DAY;

const usa = { instrumentType: 'EQUITY', region: 'USA', delay: 1, universe: 'TOP3000' };

function trial(i: number, expression: string, sharpe: number, fitness: number, turnover: number): ResearchTrial {
  return {
    trialId: `RT${i}`,
    hypothesisId: 'H-rev',
    expression,
    state: 'done',
    alphaId: `PRV${i}`,
    error: null,
    sharpe,
    fitness,
    turnover,
    returns: 0.08 + i * 0.01,
    drawdown: 0.06,
    createdAt: t0 + 3_600_000 + i * 60_000,
  };
}

const finishedTrials: ResearchTrial[] = [
  trial(1, '-rank(ts_mean(returns, 5), rate=2)', 1.48, 1.12, 0.41),
  trial(2, '-group_rank(ts_delta(close, 5), subindustry)', 1.31, 0.94, 0.47),
  trial(3, '-rank(ts_mean(returns, 10), rate=2)', 1.06, 0.71, 0.29),
  trial(4, '-rank(ts_zscore(returns, 21), rate=2)', 0.74, 0.49, 0.22),
];

const finished: ResearchRun = {
  id: 'R-reversal',
  topic: 'short-term reversal and liquidity provision',
  scope: usa,
  status: 'done',
  stage: 'done',
  round: 1,
  maxRounds: 2,
  budgetSims: 6,
  simsUsed: 4,
  note: 'Done: 4 simulations, 1 worth a closer look. Nothing was submitted.',
  reportMd: [
    '# short-term reversal and liquidity provision',
    '',
    '## Summary',
    '',
    'Weekly losers rebound in the following week; the sources tie it to market makers being paid for absorbing order imbalances. In USA TOP3000 the simplest form held up in-sample; longer windows faded, as the mechanism predicts.',
    '',
    '## What to review',
    '',
    '- `-rank(ts_mean(returns, 5), rate=2)`: Sharpe 1.48, fitness 1.12. In-sample only, one of four tries; check its sub-universe robustness before deciding.',
    '',
    '## Sources',
    '',
    '- [Short-Term Reversal and Liquidity](https://example.org/reversal): market makers earn the reversal.',
    '  > losers over the past week rebound the next week',
    '',
    '## Simulations (4 of 6 budgeted)',
    '',
    '| Hypothesis | Expression | Sharpe | Fitness | Turnover | Verdict |',
    '|---|---|---|---|---|---|',
    ...finishedTrials.map((t, i) => `| Weekly losers rebound | \`${t.expression}\` | ${t.sharpe?.toFixed(2)} | ${t.fitness?.toFixed(2)} | ${((t.turnover ?? 0) * 100).toFixed(1)}% | ${i === 0 ? 'promising' : 'weak'} |`),
    '',
    'Nothing was submitted. Review the promising alphas in Alphas or the Race queue, and submit what you choose.',
  ].join('\n'),
  createdAt: t0,
  updatedAt: t0 + 5 * 3_600_000,
};

const finishedSteps: ResearchStep[] = [
  [0, 'pitwall', 'Started on “short-term reversal and liquidity provision” in USA·1·TOP3000, with up to 6 simulations over 2 rounds'],
  [1, 'scout', 'Searched papers for “short-term reversal liquidity”: 9 found'],
  [2, 'scout', 'Read https://example.org/reversal (Short-Term Reversal and Liquidity)'],
  [3, 'scout', 'Kept 2 sources: weekly losers rebound; the reversal is the price of liquidity.'],
  [4, 'strategist', 'Pre-registered 1 hypothesis, 6 simulations each: Weekly losers rebound'],
  [5, 'engineer', '-rank(ts_std_dev(volume, 5)) → -rank(ts_std_dev(volume, 21)) (window raised to suit a daily field)'],
  [6, 'engineer', 'Queued 2 simulations'],
  [7, 'analyst', 'Round 1: 1 promising of 2 results. Try longer windows and a peer-group rank.'],
  [8, 'engineer', 'Queued 2 simulations'],
  [9, 'analyst', 'Round 2: 1 promising of 4 results. Longer windows fade, as the mechanism predicts.'],
  [10, 'scribe', 'Done: 4 simulations, 1 worth a closer look. Nothing was submitted.'],
].map(([i, role, message]) => ({ id: Number(i), role: String(role), at: t0 + Number(i) * 1_800_000, message: String(message), data: null }));

interface PreviewRun {
  run: ResearchRun;
  steps: ResearchStep[];
  startedAt: number;
}

const runs = new Map<string, PreviewRun>([[finished.id, { run: finished, steps: finishedSteps, startedAt: t0 }]]);

/** A preview run moves to the next agent every few seconds. */
function advance(p: PreviewRun) {
  const r = p.run;
  if (r.status !== 'running' && r.status !== 'waiting') return;
  const step = Math.floor((Date.now() - p.startedAt) / 4000);
  const order: (AgentStage | 'done')[] = [...STAGES, 'done'];
  const at = Math.min(step, order.length - 1);
  const stage = order[at];
  if (stage === r.stage) return;
  r.stage = stage;
  r.updatedAt = Date.now();
  const say = (role: string, message: string) => p.steps.push({ id: p.steps.length, role, at: Date.now(), message, data: null });
  if (stage === 'strategist') {
    if (!r.topic) r.topic = 'analyst revisions in under-covered fundamentals';
    say('scout', 'Kept 3 sources (preview)');
  } else if (stage === 'engineer') {
    say('strategist', 'Pre-registered 2 hypotheses (preview)');
  } else if (stage === 'analyst') {
    r.simsUsed = Math.min(r.budgetSims, 4);
    r.status = 'waiting';
    r.note = `Waiting for ${r.simsUsed} simulations (they run in the Race queue while you are signed in)`;
    say('engineer', `Queued ${r.simsUsed} simulations (preview)`);
    return;
  } else if (stage === 'scribe') {
    r.status = 'running';
    say('analyst', 'Round 1: 1 promising of 4 results (preview)');
  } else if (stage === 'done') {
    r.status = 'done';
    r.note = `Done: ${r.simsUsed} simulations, 1 worth a closer look. Nothing was submitted.`;
    r.reportMd = `# ${r.topic}\n\n## Summary\n\nA preview run: the desktop app's agents write the real report.\n`;
    say('scribe', r.note);
    return;
  }
  r.status = 'running';
  r.note = `The ${TITLES[stage as AgentStage]} is working`;
}

function trialsOf(id: string): ResearchTrial[] {
  return id === finished.id ? finishedTrials : [];
}

function view(p: PreviewRun): ResearchRunView {
  advance(p);
  const trials = trialsOf(p.run.id);
  return {
    ...p.run,
    sources: p.run.id === finished.id ? 2 : p.run.stage === 'scout' ? 0 : 3,
    trials: trials.length,
    done: trials.filter((t) => t.state === 'done').length,
    promising: p.run.id === finished.id ? 1 : 0,
    bestSharpe: trials.reduce<number | null>((m, t) => (t.sharpe != null && (m == null || t.sharpe > m) ? t.sharpe : m), null),
  };
}

export function previewAgentRuns(gate: () => void): AgentRunsApi {
  const overview = (): AgentRunsOverview => {
    const live = [...runs.values()].some((p) => p.run.status === 'running' || p.run.status === 'waiting');
    const agents: AgentView[] = STAGES.map((s, i) => ({ stage: s, title: TITLES[s], seat: SEATS[s], running: live, pid: live ? 41_000 + i : null, since: live ? Date.now() - 60_000 : null }));
    return {
      agents,
      agentError: null,
      browser: 'chrome-headless-shell',
      pdf: true,
      crew: 'Claude (Anthropic) · preview',
      runs: [...runs.values()].map(view).sort((a, b) => b.createdAt - a.createdAt),
    };
  };
  return {
    async agentRuns() {
      gate();
      return overview();
    },
    async agentRun(id) {
      gate();
      const p = runs.get(id);
      if (!p) throw { code: 'not_found', message: `research run ${id}` };
      advance(p);
      const isFinished = id === finished.id;
      const detail: ResearchDetail = {
        run: { ...p.run },
        sources: isFinished
          ? [
              { url: 'https://example.org/reversal', title: 'Short-Term Reversal and Liquidity', quote: 'losers over the past week rebound the next week', mechanism: 'Market makers are paid for absorbing order imbalances.', fetchedAt: t0 + 600_000 },
              { url: 'https://example.org/liquidity', title: 'Liquidity Provision and Reversals', quote: null, mechanism: 'Reversals are larger where liquidity is scarce.', fetchedAt: t0 + 900_000 },
            ]
          : [],
        steps: [...p.steps].reverse(),
        trials: trialsOf(id),
        hypotheses: isFinished
          ? [{ id: 'H-rev', title: 'Weekly losers rebound', mechanism: 'Liquidity providers are paid to absorb order imbalances.', killCriteria: 'Dropped if no draft reaches in-sample Sharpe 1.0 with fitness 0.7, or the sign is the opposite', expectedSign: -1, status: 'active', judged: 'supported', why: 'The 5-day form clears the bar; longer windows fade as predicted.' }]
          : [],
        verdicts: isFinished ? finishedTrials.map((t, i) => ({ trialId: t.trialId, verdict: i === 0 ? 'promising' : 'weak', why: i === 0 ? 'Clears the bar in-sample.' : 'Below the bar.' })) : null,
        category: isFinished ? { id: 'pv', label: 'Price Volume' } : null,
        fields: isFinished
          ? [
              { id: 'returns', dataset: 'pv1', category: 'pv', coverage: 0.99, history: 0.98, researchers: 0, alphas: 0, why: 'The weekly loss is the signal the papers describe.', source: 'https://example.org/reversal' },
              { id: 'pv_turnover_ratio', dataset: 'pv1', category: 'pv', coverage: 0.96, history: 0.93, researchers: 2, alphas: 5, why: 'Reversals are larger where liquidity is scarce.', source: 'https://example.org/liquidity' },
            ]
          : null,
        rejected: isFinished ? [{ id: 'vwap', why: 'crowded: thousands of alphas use it' }, { id: 'pv_update_seq', why: 'bookkeeping' }] : null,
      };
      return detail;
    },
    async agentRunStart(req: AgentRunStart) {
      gate();
      if (!req.scope.region || !req.scope.universe) throw { code: 'invalid', message: 'choose the region and universe the simulations run in' };
      if (req.budgetSims < 1 || req.budgetSims > 200) throw { code: 'invalid', message: 'a run may spend 1 to 200 simulations' };
      if (req.shortlist != null && (req.shortlist < 10 || req.shortlist > 300)) throw { code: 'invalid', message: 'the Scout weighs 10 to 300 fields' };
      const id = `R${Date.now().toString(36)}`;
      const now = Date.now();
      const run: ResearchRun = {
        id,
        topic: req.topic.trim(),
        scope: req.scope,
        status: 'running',
        stage: 'scout',
        round: 0,
        maxRounds: Math.min(4, Math.max(1, req.maxRounds)),
        budgetSims: req.budgetSims,
        simsUsed: 0,
        note: 'The Scout is working',
        reportMd: null,
        createdAt: now,
        updatedAt: now,
      };
      runs.set(id, { run, steps: [{ id: 0, role: 'pitwall', at: now, message: `Started on ${req.category ? `the ${req.category} category` : req.topic.trim() ? `“${req.topic.trim()}”` : 'a gap in your coverage'} in ${req.scope.region}·${req.scope.delay}·${req.scope.universe}, with up to ${req.budgetSims} simulations; the Scout weighs ${req.shortlist ?? 100} fields`, data: null }], startedAt: now });
      return id;
    },
    async agentRunStop(id) {
      gate();
      const p = runs.get(id);
      if (p && (p.run.status === 'running' || p.run.status === 'waiting')) {
        p.run.status = 'stopped';
        p.run.note = 'Stopped by you';
      }
    },
    async agentRunDelete(id) {
      gate();
      runs.delete(id);
    },
    async agentsRestart() {
      gate();
      return overview();
    },
  };
}
