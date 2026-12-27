// Browser preview of Mission Control: missions are planned from your words, and started campaigns
// advance on a timer, so the screen can be developed without BRAIN. Nothing here simulates anything
// real; the desktop app runs the Rust engine.

import { PRESETS, defaultCharters, messages as boardMessages, post, roleTools, threads as boardThreads } from './previewAgents';
import type {
  ApiLogRow,
  AiCallRow,
  AiUsage,
  AiOverview,
  AiSettings,
  Api,
  AutopilotCharter,
  AutopilotStatus,
  Charter,
  ProviderConfig,
  ProviderView,
  Archetype,
  Campaign,
  CampaignCard,
  CampaignSpec,
  Candidate,
  DataStrategy,
  JournalEntry,
  Lesson,
  Mission,
  MissionCard,
  MissionDetail,
  MissionPlan,
  RoleView,
  StageName,
  StructureClass,
  Task,
} from './types';

type ResearchApi = Pick<
  Api,
  | 'researchOverview'
  | 'missionPlan'
  | 'quotaExperiment'
  | 'researchMode'
  | 'missionDetail'
  | 'missionSavePlan'
  | 'missionStart'
  | 'missionAction'
  | 'campaignDetail'
  | 'candidateTimeline'
  | 'campaignAmend'
  | 'campaignThemes'
  | 'campaignReport'
  | 'campaignAction'
  | 'reviewQueue'
  | 'candidateReview'
  | 'candidateDossier'
  | 'journalNote'
  | 'journalEdit'
  | 'proposalDecide'
  | 'journalDelete'
  | 'tasks'
  | 'taskView'
  | 'taskAction'
  | 'lessons'
  | 'lessonAdd'
  | 'lessonUpdate'
  | 'lessonDelete'
  | 'archetypes'
  | 'archetypeEnable'
  | 'aiOverview'
  | 'aiSave'
  | 'aiSetKey'
  | 'aiModels'
  | 'aiTest'
  | 'aiSaveRole'
  | 'aiLog'
  | 'aiUsage'
  | 'apiLog'
  | 'aiCharterSave'
  | 'crewThreads'
  | 'crewMessages'
  | 'crewNote'
  | 'autopilots'
  | 'autopilotGet'
  | 'autopilotSave'
  | 'autopilotAction'
>;

let seq = 0;
const id = (p: string) => `${p}${Date.now().toString(36)}${(seq++).toString(36)}`.toUpperCase();
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

const missions = new Map<string, Mission>();
const campaigns = new Map<string, Campaign>();
const specs = new Map<string, CampaignSpec>();
const candidates = new Map<string, Candidate[]>();
/** Every preview task (campaigns and sync jobs share the task list, as in the app). */
export const tasks = new Map<string, Task>();
const journal: JournalEntry[] = [];
let journalSeq = 1;
let lastTick = Date.now();

const ARCHETYPES: Archetype[] = [
  ['sf-reversal', 'Short-term reversal', 'singleField', '-rank(ts_delta({f}, {w}))', 'Prices overshoot on liquidity demand and partly revert as providers are paid.'],
  ['sf-drift', 'Slow drift', 'singleField', 'rank(ts_mean({f}, {w}))', 'Slowly diffusing information keeps moving prices in the same direction.'],
  ['sd-ratio', 'Efficiency ratio', 'singleDataset', 'rank({a} / {b})', 'A firm that turns more of one quantity into another is better run.'],
  ['sd-divergence', 'Divergence', 'singleDataset', 'rank(ts_zscore({a}, {w}) - ts_zscore({b}, {w}))', 'Two measures of the same thing drifting apart signal a mispricing.'],
  ['cd-confirmed', 'Confirmed signal', 'crossDataset', 'rank({a}) * rank({b})', 'A signal confirmed by an independent source is more likely to be real.'],
].map(([aid, name, structure, template, rationale]) => ({
  id: aid,
  version: 1,
  name,
  template,
  rationale,
  expectedSign: 1,
  horizon: 'weeks',
  structure: structure as StructureClass,
  categories: [],
  builtin: true,
  enabled: true,
}));

const lessons: Lesson[] = [];

let settings: AiSettings = { provider: 'anthropic', privacy: 'providerMetadata', deepModel: null, fastModel: null, dailyTokens: 1_000_000, localUrl: null, providers: [], crossReview: true, generalProvider: null, generalModel: null };
/** Provider ids whose key is "stored" (the preview keeps no keys). */
const keys = new Set<string>();
const roleOverrides = new Map<string, { enabled: boolean; provider: string | null; model: string | null; budget: number | null }>();
let charters: Record<string, Charter> = defaultCharters();

function providerConfigs(): ProviderConfig[] {
  const builtin: ProviderConfig[] = [
    { id: 'anthropic', preset: 'anthropic', baseUrl: null, jsonSchema: null, local: null, enabled: true },
    { id: 'local', preset: 'ollama', baseUrl: settings.localUrl, jsonSchema: null, local: null, enabled: true },
  ];
  const all = [...builtin.filter((b) => !settings.providers.some((x) => x.id === b.id)), ...settings.providers];
  return all.sort((a, b) => Number(a.id !== settings.provider) - Number(b.id !== settings.provider));
}

function providerViews(): ProviderView[] {
  return providerConfigs().map((config) => {
    const preset = PRESETS.find((x) => x.id === config.preset);
    const base = config.baseUrl || preset?.base || '';
    const local = config.local ?? (!!preset?.local || /^https?:\/\/(localhost|127\.0\.0\.1)/.test(base));
    return { config, label: preset?.label ?? config.preset, base, local, needsKey: !local && (preset?.needsKey ?? true), keyStored: keys.has(config.id), default: config.id === settings.provider, builtin: !settings.providers.some((x) => x.id === config.id) };
  });
}

/** Providers the crew could connect: on, and with a key unless local. */
const connected = () =>
  providerViews().filter(
    (v) =>
      v.config.enabled &&
      (v.keyStored || !v.needsKey) &&
      (settings.privacy !== 'localOnly' || v.local) &&
      // As in the app, the built-in local runtime joins only when it is the default or has an address.
      (v.config.id !== 'local' || settings.provider === 'local' || !!settings.localUrl || !v.builtin),
  );
let researchMode: 'rules' | 'ai' = 'rules';
const hasKey = () => researchMode === 'ai' && connected().some((v) => v.default);
const aiLog: AiCallRow[] = [];
const ROLES: [string, string, boolean, 'deep' | 'fast', number][] = [
  ['strategist', 'Strategist', false, 'deep', 80_000],
  ['engineer', 'Engineer', false, 'deep', 60_000],
  ['scrutineer', 'Scrutineer', true, 'deep', 40_000],
  ['analyst', 'Analyst', true, 'deep', 30_000],
  ['scribe', 'Scribe', false, 'fast', 12_000],
  ['librarian', 'Librarian', false, 'fast', 20_000],
  ['principal', 'Team Principal', false, 'deep', 20_000],
];

const crewLabel = () => {
  if (settings.privacy === 'off') return 'rules (AI is off)';
  const seats = connected();
  return seats.length ? seats.map((v) => `${v.config.id}:${v.default ? (settings.deepModel ?? 'preview-model') : 'preview-model'}`).join(' + ') : 'rules (no API key; add one in Settings → AI & crew)';
};

function note(kind: string, actor: string, message: string, campaignId: string | null, missionId: string | null) {
  journal.push({ id: journalSeq++, campaignId, missionId, at: Date.now(), kind, actor, message, data: null, editable: kind === 'note' });
}

function spec(region: string, universe: string, categories: string[], structures: StructureClass[], sims: number, lowTurnover: boolean): CampaignSpec {
  const share = 1 / structures.length;
  return {
    scope: { instrumentType: 'EQUITY', region, delay: 1, universe },
    settings: { neutralization: 'SUBINDUSTRY', decay: lowTurnover ? 4 : 0, truncation: 0.08, pasteurization: 'ON', nanHandling: 'OFF', unitHandling: 'VERIFY', testPeriod: 'P2Y' },
    structures: structures.map((s) => ({ structure: s, share })),
    maxFields: 2,
    categories,
    datasets: [],
    archetypes: [],
    minCoverage: 0.6,
    preferUncrowded: true,
    budget: { sims, simsPerDay: 1500, aiTokens: 200_000, wallHours: 72 },
    waveSize: 10,
    gates: { minSharpe: 1.25, minFitness: 1, minTurnover: 0.01, maxTurnover: lowTurnover ? 0.25 : 0.7, minMarginBps: null, brainChecks: true, minDeflated: 0.95, maxSelfCorrelation: 0.7, minRecentSharpe: 0.5 },
    stop: { shortlistTarget: 5, maxWavesWithoutProgress: 8 },
    refine: { enabled: true, maxPerSurvivor: 3 },
    // As the planner's agents choose: two other neutralizations, survivors only.
    sweep: { universes: [], neutralizations: ['INDUSTRY', 'MARKET'], every: false },
    generator: { sources: { templates: 0.4, grammar: 0.35, mutation: 0.25 }, data: 'balanced', maxPerFamilyPerWave: 2, maxPerFamily: 12, excludeOperators: [] },
    useAi: true,
    hoursUtc: [],
  };
}

/** A plan from your words, roughly as the recommender reads them. */
function plan(intent: string): MissionPlan {
  const t = intent.toLowerCase();
  const region = ['eur', 'asi', 'chn', 'glb', 'usa'].find((r) => new RegExp(`\\b${r}\\b`).test(t))?.toUpperCase() ?? 'USA';
  const universe = { USA: 'TOP3000', EUR: 'TOP2500', ASI: 'MINVOL1M', CHN: 'TOP2000U', GLB: 'TOP3000' }[region] ?? 'TOP3000';
  const cats = ['fundamental', 'analyst', 'news', 'sentiment', 'model', 'option', 'pv'].filter((c) => t.includes(c === 'pv' ? 'price' : c));
  const structures: StructureClass[] = [];
  if (t.includes('single field') || t.includes('single-field')) structures.push('singleField');
  if (t.includes('single dataset') || t.includes('single-dataset')) structures.push('singleDataset');
  if (t.includes('cross')) structures.push('crossDataset');
  const sims = Number(t.match(/(\d+)\s*sim/)?.[1] ?? 0);
  const chosen = cats.length ? cats : intent.trim() ? ['fundamental', 'analyst'] : ['analyst', 'model', 'news'];
  const per = sims ? Math.max(10, Math.floor(sims / chosen.length)) : 200;
  const low = t.includes('low turnover') || t.includes('low-turnover');
  const campaignsPlanned = chosen.map((c) => ({
    name: `${region}·1·${universe} · ${c}`,
    objective: `Distinct, uncorrelated ${c} alphas in ${region}·1`,
    why: `${c === 'analyst' ? 0 : 1} submitted alpha(s) in this pyramid (target 3); busiest dataset has ${c === 'fundamental' ? '2,140' : '612'} researchers`,
    spec: spec(region, universe, c === 'pv' || !structures.includes('crossDataset') ? [c] : [c, 'pv'], structures.length ? structures : ['singleField', 'singleDataset', 'crossDataset'], per, low),
  }));
  return {
    title: intent.trim() ? intent.trim().replace(/^./, (m) => m.toUpperCase()).slice(0, 60) : 'Recommended mission',
    summary: `${campaignsPlanned.length} campaign(s) in ${region}, ${per * campaignsPlanned.length} simulations at most.`,
    rationale: [
      intent.trim() ? `Read from your request: ${region}${cats.length ? `, ${cats.join(', ')}` : ''}${structures.length ? `, ${structures.join(', ')}` : ''}.` : 'Recommended from your coverage gaps: a few distinct alphas in many pyramids.',
      'Structure mix: single-field, single-dataset and cross-dataset alphas (at most two categories); multi-field alphas use at most two fields.',
      'Every simulation is counted against its family; candidates must reach a deflated Sharpe of 0.95 and stay under 0.7 self-correlation.',
    ],
    campaigns: campaignsPlanned,
    estimatedSims: per * campaignsPlanned.length,
    estimatedHours: (per / 1500) * 24,
    warnings: ['Preview: plans come from a stand-in. In the desktop app the Strategist (or the recommender) reads your synced catalog and coverage.'],
  };
}

function retotal(p: MissionPlan): MissionPlan {
  const sims = p.campaigns.reduce((s, c) => s + c.spec.budget.sims, 0);
  return { ...p, estimatedSims: sims, estimatedHours: Math.max(...p.campaigns.map((c) => (c.spec.budget.sims / Math.max(1, c.spec.budget.simsPerDay)) * 24), 0) };
}

const FIELDS: Record<string, string[]> = {
  fundamental: ['assets', 'sales', 'operating_income', 'cashflow_op', 'debt'],
  analyst: ['est_eps', 'est_revisions', 'est_dispersion'],
  news: ['nws12_sentiment', 'nws12_volume'],
  sentiment: ['snt_buzz', 'snt_score'],
  model: ['mdl_value', 'mdl_quality'],
  option: ['opt_iv30', 'opt_skew'],
  pv: ['close', 'volume', 'returns'],
};

function fakeCandidate(c: Campaign, s: CampaignSpec, n: number): Candidate {
  const arch = ARCHETYPES[n % ARCHETYPES.length];
  const pool = FIELDS[s.categories[0]] ?? FIELDS.pv;
  const other = FIELDS[s.categories[1] ?? s.categories[0]] ?? FIELDS.pv;
  const a = pool[n % pool.length];
  const b = arch.structure === 'crossDataset' ? other[(n + 1) % other.length] : pool[(n + 1) % pool.length];
  const w = [5, 10, 21, 42, 63, 126, 252][n % 7];
  const expression = arch.template.replace('{f}', a).replace('{a}', a).replace('{b}', b).replace(/\{w\}/g, String(w));
  const roll = (n * 7919) % 100;
  const stage: StageName = roll < 55 ? 'rejected' : roll < 75 ? 'screened' : roll < 88 ? 'local' : roll < 94 ? 'robust' : 'described';
  const gates = ['sharpe', 'fitness', 'turnover', 'integrity', 'self-correlation', 'scrutineer', 'plateau'];
  return {
    id: id('C'),
    campaignId: c.id,
    specVersion: 1,
    wave: Math.floor(n / s.waveSize) + 1,
    arm: `${arch.id}|${s.categories.join('+')}`,
    archetypeId: arch.id,
    archetypeVersion: 1,
    expression,
    canonicalHash: null,
    familyHash: null,
    structure: arch.structure,
    fields: arch.structure === 'singleField' ? [a] : [a, b],
    settings: {},
    requestHash: id('R'),
    rationale: arch.rationale,
    origin: 'generator',
    parentId: null,
    stage,
    rejectGate: stage === 'rejected' ? gates[n % gates.length] : null,
    trialId: id('T'),
    alphaId: `PRV${String(n).padStart(5, '0')}`,
    metrics: { sharpe: 0.6 + (roll % 25) / 10, fitness: 0.5 + (roll % 20) / 10, turnover: 0.05 + (roll % 30) / 100 },
    score: stage === 'described' ? 1 + (roll % 20) / 10 : null,
    description: stage === 'described' ? `Idea: ${arch.rationale}\nData: ${[a, b].join(', ')}.\nOperators: ${expression.match(/[a-z_]+(?=\()/g)?.join(', ')}.` : null,
    createdAt: Date.now(),
    updatedAt: Date.now(),
  };
}

/** Advances running campaigns: about four simulations a second in the preview. */
function tick() {
  const now = Date.now();
  const steps = Math.floor((now - lastTick) / 250);
  if (steps <= 0) return;
  lastTick = now;
  for (const c of campaigns.values()) {
    if (c.status !== 'running') continue;
    const s = specs.get(c.id);
    if (!s) continue;
    const list = candidates.get(c.id) ?? [];
    const add = Math.min(steps, s.budget.sims - c.simsUsed);
    for (let i = 0; i < add; i++) list.push(fakeCandidate(c, s, list.length));
    candidates.set(c.id, list);
    c.simsUsed += add;
    c.waves = Math.ceil(c.simsUsed / s.waveSize);
    const t = c.taskId ? tasks.get(c.taskId) : undefined;
    if (t) t.progress = { done: c.simsUsed, total: s.budget.sims, message: `${c.simsUsed} simulations, ${list.filter((x) => x.stage === 'described').length} shortlisted` };
    if (add > 0 && c.simsUsed % s.waveSize < add) note('wave', crewLabel(), `Wave ${c.waves}: ${s.waveSize} new candidate(s)`, c.id, c.missionId);
    if (c.simsUsed >= s.budget.sims) {
      c.status = 'completed';
      c.stopReason = `simulation budget of ${s.budget.sims} used`;
      if (t) t.state = 'done';
      note('stop', 'system', `Finished: ${c.stopReason}`, c.id, c.missionId);
      const m = c.missionId ? missions.get(c.missionId) : undefined;
      if (m && [...campaigns.values()].filter((x) => x.missionId === m.id).every((x) => x.status === 'completed')) {
        m.status = 'completed';
        const summary = [...campaigns.values()].filter((x) => x.missionId === m.id).map((x) => `${x.name}: ${x.simsUsed} simulations, ${funnel(x.id).described ?? 0} shortlisted`).join('\n');
        note('summary', crewLabel(), summary, null, m.id);
        post(m.id, 'principal', 'you', 'decision', summary);
      }
    }
  }
  autopilotTick();
}

function funnel(cid: string): Record<string, number> {
  const out: Record<string, number> = {};
  for (const c of candidates.get(cid) ?? []) out[c.stage] = (out[c.stage] ?? 0) + 1;
  return out;
}

function campaignCard(c: Campaign): CampaignCard {
  const rejections = new Map<string, number>();
  for (const x of candidates.get(c.id) ?? []) if (x.rejectGate) rejections.set(x.rejectGate, (rejections.get(x.rejectGate) ?? 0) + 1);
  return { campaign: c, funnel: funnel(c.id), rejections: [...rejections.entries()].sort((a, b) => b[1] - a[1]), budget: specs.get(c.id)?.budget.sims ?? 0, task: c.taskId ? (tasks.get(c.taskId) ?? null) : null };
}

function missionCard(m: Mission): MissionCard {
  const cs = [...campaigns.values()].filter((c) => c.missionId === m.id);
  return {
    id: m.id,
    title: m.plan.title,
    intent: m.intent,
    mode: m.mode,
    status: m.status,
    planner: m.planner,
    createdAt: m.createdAt,
    campaigns: Math.max(cs.length, m.plan.campaigns.length),
    simsUsed: cs.reduce((s, c) => s + c.simsUsed, 0),
    simsBudget: m.plan.estimatedSims,
    shortlisted: cs.reduce((s, c) => s + (funnel(c.id).described ?? 0), 0),
  };
}

function detail(mid: string): MissionDetail {
  tick();
  const m = missions.get(mid);
  if (!m) throw { kind: 'store', message: `mission ${mid} not found` };
  const cs = [...campaigns.values()].filter((c) => c.missionId === mid && !c.deletedAt);
  const ids = new Set(cs.map((c) => c.id));
  return {
    mission: m,
    plan: m.plan,
    campaigns: cs.map(campaignCard),
    journal: journal.filter((j) => j.missionId === mid || (j.campaignId && ids.has(j.campaignId))).sort((a, b) => b.at - a.at || b.id - a.id),
  };
}

function aiOverview(): AiOverview {
  const roles: RoleView[] = ROLES.map(([role, label, sendsExpressions, tier, defaultBudget]) => {
    const o = roleOverrides.get(role);
    const routeProvider = o?.provider ?? settings.provider;
    const own = settings.providers.find((x) => x.id === routeProvider);
    const pick = tier === 'deep' ? (routeProvider === settings.provider ? settings.deepModel : null) ?? own?.deepModel ?? null : (routeProvider === settings.provider ? settings.fastModel ?? settings.deepModel : null) ?? own?.fastModel ?? own?.deepModel ?? null;
    const routeModel = o?.model ?? pick;
    const routeNote = o?.model ? `set for this role, on ${routeProvider}` : routeModel ? `${routeProvider}'s ${tier} model (${o?.provider ? 'set for this role' : 'the default provider'})` : `${routeProvider}: Pitwall picks its newest most capable`;
    return { role, label, enabled: o?.enabled ?? true, provider: o?.provider ?? null, model: o?.model ?? null, budget: o?.budget ?? null, defaultBudget, sendsExpressions, tier, routeProvider, routeModel, routeNote };
  });
  return { settings, keyStored: connected().some((v) => v.default), crew: crewLabel(), tokens24h: aiLog.reduce((s, c) => s + c.inputTokens + c.outputTokens, 0), roles, providers: providerViews(), presets: PRESETS, charters };
}

interface PreviewAutopilot {
  autopilot: AutopilotStatus['autopilot'];
  charter: AutopilotCharter;
  missionIds: string[];
  round: number;
  dry: number;
  reviewed: string[];
  busy: boolean;
}

const autopilots = new Map<string, PreviewAutopilot>();
/** The preview's own API, so an autopilot can plan and start missions like you would. */
let research: ResearchApi | null = null;

function charterProblems(c: AutopilotCharter): string[] {
  const p: string[] = [];
  if (!c.goal.trim()) p.push('the goal is empty');
  if (c.targetShortlisted < 1) p.push('the target must be at least one shortlisted candidate');
  if (c.maxSims < 20 || c.simsPerMission < 20) p.push('budgets below 20 simulations cannot fund a mission');
  if (c.simsPerMission > c.maxSims) p.push('a mission cannot have more simulations than the whole autopilot');
  if (c.maxMissions < 1 || c.maxHours <= 0 || c.simsPerDay < 1) p.push('missions, hours and simulations per day must be above zero');
  if (c.stopAfterDryMissions < 1) p.push('stop after at least one mission without progress');
  return p;
}

function status(a: PreviewAutopilot): AutopilotStatus {
  const list = a.missionIds
    .map((mid) => missions.get(mid))
    .filter((m): m is Mission => !!m)
    .map((m) => {
      const cs = [...campaigns.values()].filter((c) => c.missionId === m.id);
      return { id: m.id, title: m.plan.title, intent: m.intent, status: m.status, sims: cs.reduce((s, c) => s + c.simsUsed, 0), shortlisted: cs.reduce((s, c) => s + (funnel(c.id).described ?? 0), 0) };
    });
  return {
    autopilot: { ...a.autopilot, missions: a.missionIds.length },
    charter: a.charter,
    simsUsed: list.reduce((s, m) => s + m.sims, 0),
    shortlisted: list.reduce((s, m) => s + m.shortlisted, 0),
    missions: list,
    runningMissions: list.filter((m) => ['running', 'paused', 'draft'].includes(m.status)).length,
    task: null,
  };
}

const STRATEGIES: DataStrategy[] = ['balanced', 'valueScore', 'leastCrowded', 'pyramidMultiplier', 'coverage'];

/** One step for each running autopilot: review finished missions, stop at a clear point, or start the next. */
function autopilotTick() {
  for (const a of autopilots.values()) {
    if (a.autopilot.status !== 'running' || a.busy || a.autopilot.deletedAt || !research) continue;
    const aid = a.autopilot.id;
    const c = a.charter;
    let st = status(a);
    for (const m of st.missions) {
      if (!['completed', 'stopped', 'failed'].includes(m.status) || a.reviewed.includes(m.id)) continue;
      a.reviewed.push(m.id);
      a.dry = m.shortlisted ? 0 : a.dry + 1;
      post(aid, 'principal', 'strategist', 'handoff', `${m.title}: ${m.sims} simulations, ${m.shortlisted} shortlisted (${m.shortlisted ? 'progress' : `${a.dry} in a row without progress`}).`);
    }
    st = status(a);
    const end = (reason: string) => {
      a.autopilot.status = 'completed';
      a.autopilot.stopReason = reason;
      a.autopilot.finishedAt = Date.now();
      post(aid, 'principal', 'you', 'stop', `Finished: ${reason}`);
    };
    if (st.shortlisted >= c.targetShortlisted) {
      end(`goal reached: ${st.shortlisted} shortlisted (target ${c.targetShortlisted})`);
      continue;
    }
    if (a.dry >= c.stopAfterDryMissions) {
      end(`${a.dry} missions in a row found nothing new`);
      continue;
    }
    if (st.runningMissions > 0) continue;
    if (st.missions.length >= c.maxMissions) {
      end(`all ${c.maxMissions} missions done (${st.shortlisted} shortlisted)`);
      continue;
    }
    const left = c.maxSims - st.simsUsed;
    if (left < 20) {
      end(`the simulation budget of ${c.maxSims} is spent`);
      continue;
    }
    const methods = c.dataStrategies.length ? c.dataStrategies : STRATEGIES;
    const data = methods[a.round % methods.length];
    const region = c.regions.length ? c.regions[a.round % c.regions.length] : '';
    const intent = [region, ...c.categories].filter(Boolean).join(' ');
    const sims = Math.min(c.simsPerMission, left);
    const by = c.useAi && hasKey() ? 'principal' : 'rules';
    a.busy = true;
    research
      .missionPlan(intent)
      .then(async (d) => {
        const m = missions.get(d.mission.id);
        if (!m) return;
        const n = Math.max(1, m.plan.campaigns.length);
        m.plan = retotal({
          ...m.plan,
          rationale: [`Round ${a.round + 1} (${by}): ${intent || 'the least-covered pyramids'}, data chosen by ${data}.`, ...m.plan.rationale],
          campaigns: m.plan.campaigns.map((pc) => ({
            ...pc,
            spec: { ...pc.spec, useAi: c.useAi, generator: { ...pc.spec.generator, data, sources: c.sources ?? pc.spec.generator.sources }, budget: { ...pc.spec.budget, sims: Math.max(10, Math.floor(sims / n)) } },
          })),
        });
        m.autopilotId = aid;
        a.missionIds.push(m.id);
        a.round += 1;
        post(aid, 'principal', 'strategist', 'brief', `Mission ${a.missionIds.length}: ${intent || 'recommend the least-covered pyramids'} · data by ${data} · ${sims} simulations.`, by === 'principal' ? settings.provider : null, by === 'principal' ? 'preview-model' : null);
        await research?.missionStart(m.id);
      })
      .finally(() => {
        a.busy = false;
      });
  }
}

function setStatus(cid: string, status: Campaign['status']) {
  const c = campaigns.get(cid);
  if (!c || c.status === 'stopped') return;
  c.status = status;
  const t = c.taskId ? tasks.get(c.taskId) : undefined;
  if (t) t.state = status === 'running' ? 'running' : status === 'paused' ? 'paused' : status === 'stopped' ? 'cancelled' : t.state;
}

export function previewResearch(gate: () => void): ResearchApi {
  const r: ResearchApi = {
    async researchOverview() {
      gate();
      tick();
      const live = [...missions.values()].filter((m) => !m.deletedAt).sort((a, b) => b.createdAt - a.createdAt);
      const trash = [...missions.values()].filter((m) => m.deletedAt);
      const all = [...tasks.values()];
      const count = (s: Task['state']) => all.filter((t) => t.state === s).length;
      const running = [...campaigns.values()].some((c) => c.status === 'running');
      return {
        crew: crewLabel(),
        runner: { running, message: running ? 'running campaigns' : 'idle', updatedAt: Date.now() },
        missions: live.map(missionCard),
        trash: trash.map(missionCard),
        tasks: { queued: count('queued'), running: count('running'), waiting: count('waiting'), paused: count('paused'), failed: count('failed') },
        review: [...candidates.values()].flat().filter((c) => c.stage === 'described' || c.stage === 'shortlisted').length,
        aiTokens24h: aiOverview().tokens24h,
      };
    },
    async missionPlan(intent) {
      gate();
      await wait(700);
      const mid = id('M');
      const p = plan(intent);
      missions.set(mid, { id: mid, intent, mode: intent.trim() ? 'asked' : 'recommended', plan: p, planner: hasKey() ? 'Strategist · preview' : 'recommender', status: 'draft', taskId: null, deletedAt: null, createdAt: Date.now(), updatedAt: Date.now(), startedAt: null, finishedAt: null });
      note('plan', hasKey() ? 'Strategist · preview' : 'recommender', p.summary, null, mid);
      if (hasKey()) {
        post(mid, 'strategist', 'principal', 'proposal', `${p.title}: ${p.campaigns.map((c) => `${c.name} (${c.spec.budget.sims} sims, data by ${c.spec.generator.data})`).join('; ')}`, settings.provider, 'preview-model');
        post(mid, 'principal', 'you', 'decision', 'Approved. The plan stays inside what you asked for and spreads the budget over under-covered pyramids.', settings.crossReview && connected().length > 1 ? connected()[1].config.id : settings.provider, 'preview-model');
      } else post(mid, 'strategist', 'you', 'proposal', `Planned by the recommender: ${p.summary}`);
      if (hasKey()) aiLog.unshift({ id: aiLog.length + 1, ts: Date.now(), provider: 'anthropic', model: 'preview-model', feature: 'crew.strategist', inputTokens: 3200, outputTokens: 900, cacheReadTokens: 0, costEstimate: null, privacyMode: settings.privacy, payloadPreview: JSON.stringify({ request: intent }).slice(0, 200), responsePreview: '{"title": "USA single-field alphas", "campaigns": [ … ]}', ok: true });
      return detail(mid);
    },
    async researchMode(mode) {
      gate();
      if (mode) researchMode = mode;
      return researchMode;
    },
    async quotaExperiment(goal, scope, budget) {
      gate();
      if (!goal.trim() || !Number.isInteger(budget) || budget < 1 || budget > 1000) throw { kind: 'invalid', message: 'Enter a goal and a budget of 1 to 1,000 simulations' };
      const mid = id('M');
      const draft = plan(goal);
      const campaigns = draft.campaigns.slice(0, 1).map((c) => ({ ...c, spec: {
        ...c.spec, scope, useAi: false, waveSize: Math.min(5, budget), budget: { ...c.spec.budget, sims: budget, simsPerDay: budget, aiTokens: 0 },
        stop: { ...c.spec.stop, shortlistTarget: 1, maxWavesWithoutProgress: 2 },
      } }));
      const p = retotal({ ...draft, campaigns, summary: `${goal} · up to ${budget} simulations` });
      missions.set(mid, { id: mid, intent: goal, mode: 'asked', plan: p, planner: 'rules', status: 'draft', taskId: null, deletedAt: null, createdAt: Date.now(), updatedAt: Date.now(), startedAt: null, finishedAt: null });
      note('plan', 'rules', p.summary, null, mid);
      return detail(mid);
    },
    async missionDetail(mid) {
      gate();
      return detail(mid);
    },
    async missionSavePlan(mid, p) {
      gate();
      const m = missions.get(mid);
      if (!m) throw { kind: 'store', message: 'not found' };
      if (m.status !== 'draft') throw { kind: 'invalid', message: 'only a draft mission can be edited' };
      for (const c of p.campaigns) {
        if (c.spec.maxFields < 1 || c.spec.maxFields > 2) throw { kind: 'invalid', message: `${c.name}: multi-field alphas use at most two fields` };
        if (!c.spec.structures.some((s) => s.share > 0)) throw { kind: 'invalid', message: `${c.name}: the structure mix is empty` };
        if (c.spec.budget.sims <= 0) throw { kind: 'invalid', message: `${c.name}: the simulation budget is zero` };
      }
      m.plan = retotal(p);
      m.planner = 'you';
      m.updatedAt = Date.now();
      return detail(mid);
    },
    async missionStart(mid) {
      gate();
      const m = missions.get(mid);
      if (!m) throw { kind: 'store', message: 'not found' };
      if (m.deletedAt || !['draft', 'paused', 'running'].includes(m.status)) throw { kind: 'store', message: 'This mission cannot be started.' };
      if (![...campaigns.values()].some((c) => c.missionId === mid)) {
        for (const pc of m.plan.campaigns) {
          const cid = id('K');
          const tid = id('T');
          campaigns.set(cid, { id: cid, missionId: mid, hypothesisId: null, name: pc.name, objective: pc.objective, kind: 'regular', status: 'running', specVersion: 1, seed: 1, taskId: tid, simsUsed: 0, waves: 0, stopReason: null, deletedAt: null, createdAt: Date.now(), updatedAt: Date.now(), startedAt: Date.now(), finishedAt: null });
          specs.set(cid, pc.spec);
          tasks.set(tid, { id: tid, kind: 'campaign', title: `Campaign: ${pc.name}`, state: 'running', params: {}, checkpoint: {}, progress: { done: 0, total: pc.spec.budget.sims, message: 'starting' }, priority: 0, attempts: 1, leaseOwner: 'preview', leaseUntil: null, waitReason: null, notBefore: 0, lastError: null, parentId: null, subjectId: cid, createdAt: Date.now(), updatedAt: Date.now(), startedAt: Date.now(), finishedAt: null });
          note('start', 'system', 'Started', cid, mid);
          journal.push({ id: journalSeq++, campaignId: cid, missionId: mid, at: Date.now(), kind: 'proposal', actor: 'mcp:preview-agent', message: `Proposes rank(ts_delta(${(FIELDS[pc.spec.categories[0]] ?? FIELDS.pv)[0]}, 21)): changes in this quantity keep moving prices for weeks.`, data: { expression: 'rank(ts_delta(x, 21))' }, editable: false });
        }
      } else {
        for (const c of campaigns.values()) if (c.missionId === mid && c.status === 'paused') setStatus(c.id, 'running');
      }
      m.status = 'running';
      m.startedAt = Date.now();
      note('start', 'you', `Started ${m.plan.campaigns.length} campaign(s)`, null, mid);
      lastTick = Date.now();
      return detail(mid);
    },
    async missionAction(mid, action) {
      gate();
      const m = missions.get(mid);
      if (!m) throw { kind: 'store', message: 'not found' };
      const mine = [...campaigns.values()].filter((c) => c.missionId === mid);
      if (action === 'pause') {
        if (m.deletedAt || m.status !== 'running') throw { kind: 'store', message: 'Only a running mission can be paused.' };
        mine.forEach((c) => c.status === 'running' && setStatus(c.id, 'paused'));
        m.status = 'paused';
      } else if (action === 'resume') {
        if (m.deletedAt || m.status !== 'paused') throw { kind: 'store', message: 'Only a paused mission can be resumed.' };
        mine.forEach((c) => c.status === 'paused' && setStatus(c.id, 'running'));
        m.status = 'running';
        lastTick = Date.now();
      } else if (action === 'stop') {
        mine.forEach((c) => ['running', 'paused', 'draft'].includes(c.status) && setStatus(c.id, 'stopped'));
        m.status = 'stopped';
      } else if (action === 'delete') {
        // One click, as in the app: a mission still going is stopped first.
        if (m.status === 'running' || m.status === 'paused') {
          mine.forEach((c) => ['running', 'paused', 'draft'].includes(c.status) && setStatus(c.id, 'stopped'));
          m.status = 'stopped';
        }
        m.deletedAt = Date.now();
      } else if (action === 'restore') m.deletedAt = null;
      else if (action === 'purge') {
        if (!m.deletedAt) throw { kind: 'store', message: 'Move the mission to Trash before permanently deleting it.' };
        missions.delete(mid);
        for (const c of mine) {
          campaigns.delete(c.id);
          candidates.delete(c.id);
          specs.delete(c.id);
          if (c.taskId) tasks.delete(c.taskId);
        }
        return;
      }
      note(action, 'you', action[0].toUpperCase() + action.slice(1), null, mid);
    },
    async candidateTimeline(id) {
      gate();
      return { candidateId: id, expression: '', stage: 'rejected', rejectGate: 'screen', failure: 'Sharpe or fitness below the bar', gates: [], tried: [], next: null, noNext: 'the browser preview simulates nothing' };
    },
    async campaignDetail(cid) {
      gate();
      tick();
      const c = campaigns.get(cid);
      const s = specs.get(cid);
      if (!c || !s) throw { kind: 'store', message: 'not found' };
      const list = candidates.get(cid) ?? [];
      const arms = new Map<string, { pulls: number; rewards: number }>();
      for (const x of list) {
        const a = arms.get(x.arm) ?? { pulls: 0, rewards: 0 };
        a.pulls++;
        if (['local', 'robust', 'described'].includes(x.stage)) a.rewards++;
        arms.set(x.arm, a);
      }
      return {
        card: campaignCard(c),
        spec: s,
        candidates: [...list].reverse().slice(0, 500),
        journal: journal.filter((j) => j.campaignId === cid).sort((a, b) => b.at - a.at),
        arms: [...arms.entries()].map(([arm, a]) => ({ arm, pulls: a.pulls, rewards: a.rewards, alpha: 1 + a.rewards, beta: 1 + a.pulls - a.rewards })),
      };
    },
    async campaignThemes() {
      const t = (id: string, maxOperators: number | null, singleCategory: boolean, singleDataset: boolean) => ({ id, maxOperators, singleCategory, singleDataset });
      return [
        { id: 'power-pool', label: 'Power Pool', description: 'At most 8 operators (as BRAIN counts them) and every field from one data category; the structural part of the Power Pool rules.', theme: t('power-pool', 8, true, false) },
        { id: 'single-dataset', label: 'One dataset', description: 'Every field from a single dataset: no cross-dataset alphas.', theme: t('single-dataset', null, true, true) },
        { id: 'lean', label: 'Lean', description: 'At most 5 operators: short expressions overfit less and are easier to explain.', theme: t('lean', 5, false, false) },
      ];
    },
    async campaignAmend(cid, name, objective, next, reason) {
      gate();
      const c = campaigns.get(cid);
      const s = specs.get(cid);
      if (!c || !s) throw { kind: 'store', message: 'not found' };
      if (c.status === 'running') throw { kind: 'invalid', message: 'pause the campaign before amending it' };
      if (!name.trim()) throw { kind: 'invalid', message: 'a campaign needs a name' };
      if (c.startedAt && (s.kind ?? 'regular') !== (next.kind ?? 'regular')) throw { kind: 'invalid', message: 'this campaign keeps its kind; plan a new campaign for the other' };
      c.name = name.trim();
      c.objective = objective.trim();
      if (JSON.stringify(s) !== JSON.stringify(next)) {
        if (!reason.trim()) throw { kind: 'invalid', message: 'say why it changes: the reason is kept with the new version' };
        c.specVersion += 1;
        specs.set(cid, structuredClone(next));
        note('spec', 'you', `Spec version ${c.specVersion}: ${reason.trim()}`, cid, c.missionId);
      }
      c.updatedAt = Date.now();
      return this.campaignDetail(cid);
    },
    async campaignReport(cid) {
      gate();
      const c = campaigns.get(cid);
      if (!c) throw { kind: 'store', message: 'not found' };
      const slug = c.name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
      return { what: 'campaign report', path: `~/Pitwall/exports/pitwall-campaign-${slug}-${new Date().toISOString().slice(0, 10)}.md`, rows: 120 };
    },
    async campaignAction(cid, action) {
      gate();
      if (action === 'pause') setStatus(cid, 'paused');
      else if (action === 'resume') setStatus(cid, 'running');
      else if (action === 'stop') setStatus(cid, 'stopped');
      else if (action === 'delete') {
        const c = campaigns.get(cid);
        if (c) c.deletedAt = Date.now();
      } else if (action === 'restore') {
        const c = campaigns.get(cid);
        if (c) c.deletedAt = null;
      } else if (action === 'purge') campaigns.delete(cid);
    },
    async reviewQueue() {
      gate();
      tick();
      return [...campaigns.values()].flatMap((c) =>
        (candidates.get(c.id) ?? []).filter((x) => x.stage === 'described' || x.stage === 'shortlisted').map((x) => ({ candidate: x, campaignName: c.name, missionId: c.missionId })),
      ).sort((a, b) => (b.candidate.score ?? 0) - (a.candidate.score ?? 0));
    },
    async candidateReview(cid, decision) {
      gate();
      for (const list of candidates.values()) {
        const c = list.find((x) => x.id === cid);
        if (c) c.stage = decision === 'park' ? 'parked' : 'shortlisted';
      }
    },
    async candidateDossier(cid) {
      gate();
      const c = [...candidates.values()].flat().find((x) => x.id === cid);
      if (!c) throw { kind: 'store', message: 'not found' };
      return `# ${c.alphaId}\n\n- Structure: ${c.structure}\n- Stage: ${c.stage}\n\n\`\`\`\n${c.expression}\n\`\`\`\n\n## Description\n\n${c.description ?? c.rationale}\n\n## Funnel trail\n\n| Gate | Verdict |\n| --- | --- |\n| lint | pass |\n| structure | pass |\n| sharpe | pass |\n| integrity | pass |\n| self-correlation | pass |\n\n(Preview data.)`;
    },
    async journalNote(missionId, campaignId, text) {
      gate();
      note('note', 'you', text, campaignId, missionId);
      return journalSeq - 1;
    },
    async proposalDecide(jid, approve, reason) {
      gate();
      const p = journal.find((x) => x.id === jid && x.kind === 'proposal');
      if (!p) throw { kind: 'invalid', message: 'not a proposal' };
      if (journal.some((x) => x.kind.startsWith('proposal-') && (x.data as { proposal?: number } | null)?.proposal === jid)) throw { kind: 'invalid', message: 'this proposal was already decided' };
      journal.push({ id: journalSeq++, campaignId: p.campaignId, missionId: p.missionId, at: Date.now(), kind: approve ? 'proposal-approved' : 'proposal-rejected', actor: 'you', message: approve ? 'Approved the proposal' : `Rejected the proposal${reason ? `: ${reason}` : ''}`, data: { proposal: jid }, editable: false });
    },
    async journalEdit(jid, text) {
      gate();
      const j = journal.find((x) => x.id === jid);
      if (!j?.editable) throw { kind: 'store', message: 'only your notes can be edited' };
      j.message = text;
    },
    async journalDelete(jid) {
      gate();
      const i = journal.findIndex((x) => x.id === jid && x.editable);
      if (i < 0) throw { kind: 'store', message: 'only your notes can be deleted' };
      journal.splice(i, 1);
    },
    async tasks(states) {
      gate();
      tick();
      return [...tasks.values()].filter((t) => !states.length || states.includes(t.state)).sort((a, b) => b.createdAt - a.createdAt);
    },
    async taskView(tid) {
      gate();
      const task = tasks.get(tid);
      if (!task) throw { kind: 'store', message: 'not found' };
      return { task, log: [{ id: 1, at: task.createdAt, level: 'info', message: 'created' }] };
    },
    async taskAction(tid, action, priority) {
      gate();
      const t = tasks.get(tid);
      if (!t) throw { kind: 'store', message: 'not found' };
      const c = t.subjectId ? campaigns.get(t.subjectId) : undefined;
      if (c?.status === 'stopped' && (action === 'pause' || action === 'resume' || action === 'retry')) {
        throw { kind: 'store', message: 'This campaign has been stopped.' };
      }
      if (action === 'delete') {
        // One click, as in the app: a running task is cancelled, then deleted.
        tasks.delete(tid);
        return;
      }
      if (action === 'priority') t.priority = priority ?? 0;
      else t.state = action === 'pause' ? 'paused' : action === 'cancel' ? 'cancelled' : 'queued';
      if (c && action === 'pause') c.status = 'paused';
      if (c && (action === 'resume' || action === 'retry')) {
        c.status = 'running';
        t.state = 'running';
      }
      if (c && action === 'cancel') c.status = 'stopped';
    },
    async lessons(status) {
      gate();
      if (!lessons.length && [...campaigns.values()].some((c) => c.status === 'completed')) {
        lessons.push({ id: id('L'), statement: 'sd-ratio on fundamental data reached the local gates in 25% of 16 tries.', evidence: { pulls: 16, rewards: 4 }, scope: { archetype: 'sd-ratio', category: 'fundamental' }, status: 'proposed', source: 'miner', createdAt: Date.now(), updatedAt: Date.now() });
      }
      return lessons.filter((l) => !status || l.status === status);
    },
    async lessonAdd(text) {
      gate();
      const lid = id('L');
      lessons.unshift({ id: lid, statement: text, evidence: { source: 'you' }, scope: {}, status: 'verified', source: 'you', createdAt: Date.now(), updatedAt: Date.now() });
      return lid;
    },
    async lessonUpdate(lid, statement, status) {
      gate();
      const l = lessons.find((x) => x.id === lid);
      if (!l) throw { kind: 'store', message: 'not found' };
      if (statement) l.statement = statement;
      if (status) l.status = status;
      l.updatedAt = Date.now();
    },
    async lessonDelete(lid) {
      gate();
      const i = lessons.findIndex((x) => x.id === lid);
      if (i >= 0) lessons.splice(i, 1);
    },
    async archetypes() {
      gate();
      return ARCHETYPES;
    },
    async archetypeEnable(aid, enabled) {
      gate();
      const a = ARCHETYPES.find((x) => x.id === aid);
      if (a) a.enabled = enabled;
    },
    async aiOverview() {
      gate();
      return aiOverview();
    },
    async aiSave(next) {
      gate();
      settings = { ...next };
      return aiOverview();
    },
    async aiSetKey(provider, key) {
      gate();
      await wait(300);
      const pid = provider ?? settings.provider;
      if (!providerConfigs().some((x) => x.id === pid)) throw { kind: 'invalid', message: `no provider called ${pid}` };
      if (key?.trim()) keys.add(pid);
      else keys.delete(pid);
      // As in the app: while the default has no key, the first provider given one becomes it.
      const def = providerViews().find((x) => x.config.id === settings.provider);
      if (key?.trim() && pid !== settings.provider && !(def && def.config.enabled && (!def.needsKey || def.keyStored))) settings = { ...settings, provider: pid, deepModel: null, fastModel: null };
      return aiOverview();
    },
    async aiModels(provider) {
      gate();
      const pid = provider ?? settings.provider;
      const v = providerViews().find((x) => x.config.id === pid);
      if (!v) throw { kind: 'invalid', message: `no provider called ${pid}` };
      if (v.needsKey && !v.keyStored) throw { kind: 'ai', message: 'no API key: add one in Settings → AI & crew' };
      await wait(300);
      return [
        { id: `${pid}-large`, displayName: `${v.label} large (preview)`, createdAt: '2026-09-01T00:00:00Z', maxInputTokens: 1_000_000, maxTokens: 128_000, capabilities: {} },
        { id: `${pid}-small`, displayName: `${v.label} small (preview)`, createdAt: '2026-08-01T00:00:00Z', maxInputTokens: 1_000_000, maxTokens: 64_000, capabilities: {} },
      ];
    },
    async aiTest(provider, model) {
      gate();
      const pid = provider ?? settings.provider;
      const v = providerViews().find((x) => x.config.id === pid);
      if (!v) throw { kind: 'invalid', message: `no provider called ${pid}` };
      const ready = !v.needsKey || v.keyStored;
      await wait(ready ? 900 : 200);
      if (!ready) return { provider: pid, local: v.local, model: model ?? null, modelsListed: 0, listMs: 0, answerMs: null, ok: false, structured: false, reply: '', error: 'no API key: add one in Settings → AI & crew', hint: 'Add or fix its API key above, then test again.', skipped: [] };
      const slow = v.local;
      // A free Gemini key often has no quota on the largest model: the test moves on, as the crew does.
      const skipped = !model && v.config.preset === 'gemini' ? [`${pid}-large: this model is not available with this key: its quota on this key is zero (a free key often does not include it)`] : [];
      return { provider: pid, local: v.local, model: model ?? (skipped.length ? `${pid}-small` : `${pid}-large`), modelsListed: 2, listMs: 120, answerMs: slow ? 74_000 : 1_400, ok: true, structured: true, reply: '{"ok": true, "word": "alpha"}', error: null, hint: slow ? 'It works, but a tiny answer took 74s: real requests are much longer. Pick a smaller model for this computer, or give only some roles to it (Settings → AI & crew → Roles).' : null, skipped };
    },
    async aiSaveRole(role) {
      gate();
      if (role.provider && !providerConfigs().some((x) => x.id === role.provider)) throw { kind: 'invalid', message: `no provider called ${role.provider}` };
      roleOverrides.set(role.role, { enabled: role.enabled, provider: role.provider ?? null, model: role.model, budget: role.budget });
      return aiOverview();
    },
    async aiCharterSave(role, charter) {
      gate();
      if (!charter) charters = { ...charters, [role]: defaultCharters()[role] };
      else {
        if (!charter.goal.trim()) throw { kind: 'invalid', message: 'the assignment is empty' };
        const bad = charter.tools.find((t) => !roleTools(role).includes(t));
        if (bad) throw { kind: 'invalid', message: `${bad} is not a tool this role may have` };
        charters = { ...charters, [role]: { ...charter, role } };
      }
      return aiOverview();
    },
    async crewThreads() {
      gate();
      tick();
      return boardThreads().map((t) => {
        const a = autopilots.get(t.thread);
        const m = missions.get(t.thread);
        const c = campaigns.get(t.thread);
        return { ...t, title: a?.autopilot.name ?? m?.plan.title ?? c?.name ?? (t.thread === 'global' ? 'Everything' : t.thread), kind: a ? 'autopilot' : m ? 'mission' : c ? 'campaign' : t.thread === 'global' ? 'global' : 'other' };
      });
    },
    async crewMessages(thread, limit) {
      gate();
      tick();
      return boardMessages(thread, limit);
    },
    async crewNote(n) {
      gate();
      if (!n.text.trim()) throw { kind: 'invalid', message: 'the note is empty' };
      post(n.thread, 'you', n.to, 'note', n.text.trim());
      return boardMessages(n.thread, 200);
    },
    async autopilots(trash) {
      gate();
      tick();
      return [...autopilots.values()].filter((a) => !!a.autopilot.deletedAt === trash).map(status);
    },
    async autopilotGet(aid) {
      gate();
      tick();
      const a = autopilots.get(aid);
      if (!a) throw { kind: 'store', message: `autopilot ${aid} not found` };
      return status(a);
    },
    async autopilotSave(aid, name, charter) {
      gate();
      const problems = charterProblems(charter);
      if (problems.length) throw { kind: 'invalid', message: problems.join('; ') };
      if (aid) {
        const a = autopilots.get(aid);
        if (!a) throw { kind: 'store', message: 'not found' };
        a.autopilot = { ...a.autopilot, name, charter, updatedAt: Date.now() };
        a.charter = charter;
        return status(a);
      }
      const nid = id('A');
      const a: PreviewAutopilot = { autopilot: { id: nid, name, charter, status: 'draft', taskId: null, stopReason: null, missions: 0, deletedAt: null, createdAt: Date.now(), updatedAt: Date.now(), startedAt: null, finishedAt: null }, charter, missionIds: [], round: 0, dry: 0, reviewed: [], busy: false };
      autopilots.set(nid, a);
      return status(a);
    },
    async autopilotAction(aid, action) {
      gate();
      const a = autopilots.get(aid);
      if (!a) throw { kind: 'store', message: 'not found' };
      const mine = a.missionIds.map((m) => missions.get(m)).filter((m): m is Mission => !!m);
      if (action === 'start' || action === 'resume') {
        a.autopilot.status = 'running';
        a.autopilot.startedAt ??= Date.now();
        if (action === 'start' && !a.autopilot.taskId) {
          a.autopilot.taskId = id('T');
          post(aid, 'you', 'principal', 'brief', `Goal: ${a.charter.goal}. Stop at ${a.charter.targetShortlisted} shortlisted, ${a.charter.maxSims} simulations or ${a.charter.maxMissions} missions; ${a.charter.stopAfterDryMissions} missions in a row without progress end it.`);
        }
        for (const m of mine) if (m.status === 'paused') await r.missionAction(m.id, 'resume');
      } else if (action === 'pause') {
        a.autopilot.status = 'paused';
        for (const m of mine) if (m.status === 'running') await r.missionAction(m.id, 'pause');
      } else if (action === 'stop') {
        for (const m of mine) if (['running', 'paused'].includes(m.status)) await r.missionAction(m.id, 'stop');
        a.autopilot.status = 'stopped';
        a.autopilot.stopReason = 'stopped by you';
        a.autopilot.finishedAt = Date.now();
        post(aid, 'you', 'all', 'stop', 'Stopped: stopped by you');
      } else if (action === 'delete') {
        if (a.autopilot.status === 'running' || a.autopilot.status === 'paused') await r.autopilotAction(aid, 'stop');
        a.autopilot.deletedAt = Date.now();
      } else if (action === 'restore') a.autopilot.deletedAt = null;
      return status(a);
    },
    async apiLog(source, failuresOnly, limit) {
      const now = Date.now();
      const brain: ApiLogRow[] = [
        { ts: now - 4_000, source: 'brain', kind: 'brain', what: 'GET /simulations/{id}', status: 200, ok: true, latencyMs: 182, tokens: null, sent: null, response: 'still processing: asked to come back in 5s' },
        { ts: now - 61_000, source: 'brain', kind: 'brain', what: 'POST /simulations', status: 429, ok: false, latencyMs: 96, tokens: null, sent: null, response: '{"detail":"CONCURRENT_SIMULATION_LIMIT_EXCEEDED"}' },
        { ts: now - 125_000, source: 'brain', kind: 'brain', what: 'GET /alphas/{id}/correlations/prod', status: 200, ok: true, latencyMs: 640, tokens: null, sent: null, response: null },
      ];
      const ai: ApiLogRow[] = aiLog.map((c) => ({ ts: c.ts, source: c.provider, kind: 'ai', what: `${c.feature} · ${c.model}`, status: null, ok: c.ok, latencyMs: null, tokens: c.inputTokens + c.outputTokens, sent: c.payloadPreview, response: c.responsePreview }));
      let rows = source === 'brain' ? brain : source === 'ai' ? ai : source ? ai.filter((r) => r.source === source) : [...brain, ...ai];
      if (failuresOnly) rows = rows.filter((r) => !r.ok);
      return { rows: rows.sort((a, b) => b.ts - a.ts).slice(0, limit), sources: ['brain', ...new Set(aiLog.map((c) => c.provider))] };
    },
    async aiLog(limit) {
      gate();
      return aiLog.slice(0, limit);
    },
    async aiUsage() {
      gate();
      const since = (ms: number) => {
        const by = new Map<string, AiUsage>();
        for (const c of aiLog.filter((x) => x.ts >= Date.now() - ms)) {
          const k = `${c.provider}\u0000${c.model}`;
          const u = by.get(k) ?? { provider: c.provider, model: c.model, calls: 0, failures: 0, rateLimited: 0, inputTokens: 0, outputTokens: 0, lastTs: 0 };
          u.calls += 1;
          if (!c.ok) {
            u.failures += 1;
            if (/rate|quota|429/i.test(c.responsePreview ?? '')) u.rateLimited += 1;
          }
          u.inputTokens += c.inputTokens;
          u.outputTokens += c.outputTokens;
          u.lastTs = Math.max(u.lastTs, c.ts);
          by.set(k, u);
        }
        return [...by.values()].sort((a, b) => b.calls - a.calls);
      };
      return { day: since(86_400_000), week: since(7 * 86_400_000) };
    },
  };
  research = r;
  return r;
}
