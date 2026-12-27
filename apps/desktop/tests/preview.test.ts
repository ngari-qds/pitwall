import { describe, expect, it, vi } from 'vitest';
import { previewApi } from '../src/ipc/preview';
import type { Notice, SessionState, SimSettings } from '../src/ipc/types';
import { windowVariants } from '../src/screens/race/variants';
import { snap } from '../src/screens/race/SettingsPanel';
import { EMPTY_DRAFT } from '../src/lib/hypothesis';

// One module-level preview core is shared, so these run in order.
describe('browser preview core', () => {
  it('refuses everything behind the gate while signed out', async () => {
    expect(await previewApi.sessionState()).toEqual({ state: 'signedOut', email: null });
    await expect(previewApi.homeSummary()).rejects.toMatchObject({ kind: 'locked' });
    await expect(previewApi.fxCheck({ source: 'rank(close)', scope: 'regular', neutralization: null, nanHandling: null })).rejects.toMatchObject({ kind: 'locked' });
    await expect(previewApi.catalogSearch('close', null, 10)).rejects.toMatchObject({ kind: 'locked' });
  });

  it('rejects a wrong password and restores the previous state', async () => {
    await expect(previewApi.signIn('a@example.com', 'nope', true)).rejects.toMatchObject({ kind: 'invalidCredentials' });
    expect((await previewApi.sessionState()).state).toBe('signedOut');
  });

  it('walks the biometric flow and broadcasts every state', async () => {
    const seen: SessionState['state'][] = [];
    const stop = await previewApi.onSessionState((s) => seen.push(s.state));
    expect((await previewApi.signIn('bio@example.com', 'preview', true)).state).toBe('biometricRequired');
    expect((await previewApi.completeBiometric()).state).toBe('biometricRequired');
    await previewApi.openBiometric();
    expect((await previewApi.completeBiometric()).state).toBe('active');
    stop();
    expect(seen).toEqual(['authenticating', 'biometricRequired', 'active']);
  });

  it('serves the gated commands once signed in', async () => {
    const summary = await previewApi.homeSummary();
    expect(summary.quota?.remaining).toBeGreaterThan(0);
    const report = await previewApi.fxCheck({ source: 'rank(ts_mean(close, 37)', scope: 'regular', neutralization: null, nanHandling: null });
    expect(report.simulatable).toBe(false);
    expect(report.diagnostics.map((d) => d.code)).toContain('FX0001');
    const ok = await previewApi.fxCheck({ source: 'rank(ts_mean(close, 37))', scope: 'regular', neutralization: null, nanHandling: null });
    expect(ok.simulatable).toBe(true);
    expect(ok.diagnostics.map((d) => d.code)).toContain('FX0101');
    expect((await previewApi.catalogSearch('news sentiment', null, 10)).map((h) => h.id)).toEqual(['nws12_afterhsz_120_min']);
  });

  it('syncs daily PnL, then judges and correlates from it', async () => {
    await previewApi.syncAlphas(false);
    expect(await previewApi.alphaPnl('PRV00000')).toBeNull();
    expect(await previewApi.alphaCorrelations('PRV00000', 'all', 5)).toBeNull();
    expect((await previewApi.alphaIntegrity('PRV00000'))?.method).toBe('annualisedSharpe');

    const report = await previewApi.syncPnl(null, []);
    expect(report).toMatchObject({ requested: 63, stored: 63, withPnl: 63, alphas: 63, rateLimited: false });
    expect((await previewApi.homeSummary()).pnl).toEqual({ withSeries: 63, alphas: 63 });
    expect((await previewApi.alphaPnl('PRV00000'))?.values).toHaveLength(2520);

    const integrity = await previewApi.alphaIntegrity('PRV00000');
    expect(integrity).toMatchObject({ method: 'dailyPnl', familyWithPnl: 30, observations: 2520 });
    expect(integrity!.effectiveTrials).toBeGreaterThan(1);
    expect(integrity!.effectiveTrials).toBeLessThan(30);

    // PRV00030 has exactly the same code as PRV00000: it must top the list.
    const same = await previewApi.alphaCorrelations('PRV00000', 'all', 5);
    expect(same?.[0].alphaId).toBe('PRV00030');
    expect(same?.[0].rho).toBeGreaterThan(0.7);
    expect((await previewApi.alphaCorrelations('PRV00000', 'submitted', 50))?.every((c) => c.status === 'ACTIVE')).toBe(true);
  });

  it('signs out and forgets the email on request', async () => {
    expect(await previewApi.signOut(true)).toEqual({ state: 'signedOut', email: null });
    await expect(previewApi.homeSummary()).rejects.toMatchObject({ kind: 'locked' });
  });
});

describe('browser preview of Mission Control', () => {
  it('plans from words, edits, starts, progresses and trashes a mission', async () => {
    await previewApi.signIn('mc@example.com', 'preview', true);
    const planned = await previewApi.missionPlan('Low-turnover fundamental alphas in EUR, single field, 40 sims');
    expect(planned.mission.status).toBe('draft');
    expect(planned.plan.campaigns[0].spec.scope.region).toBe('EUR');
    expect(planned.plan.campaigns[0].spec.structures).toEqual([{ structure: 'singleField', share: 1 }]);
    const plan = structuredClone(planned.plan);
    plan.campaigns[0].spec.budget.sims = 8;
    await expect(previewApi.missionSavePlan(planned.mission.id, { ...plan, campaigns: [{ ...plan.campaigns[0], spec: { ...plan.campaigns[0].spec, maxFields: 3 } }] })).rejects.toMatchObject({ kind: 'invalid' });
    const saved = await previewApi.missionSavePlan(planned.mission.id, plan);
    expect(saved.plan.estimatedSims).toBe(8);
    const started = await previewApi.missionStart(planned.mission.id);
    expect(started.mission.status).toBe('running');
    await new Promise((r) => setTimeout(r, 2_300));
    const done = await previewApi.missionDetail(planned.mission.id);
    expect(done.mission.status).toBe('completed');
    expect(done.campaigns[0].campaign.simsUsed).toBe(8);
    const overview = await previewApi.researchOverview();
    expect(overview.missions.some((m) => m.id === planned.mission.id)).toBe(true);
    await previewApi.missionAction(planned.mission.id, 'delete');
    expect((await previewApi.researchOverview()).trash).toHaveLength(1);
    // The key is never returned, only whether one is stored.
    const ai = await previewApi.aiSetKey(null, 'sk-preview');
    expect(ai.keyStored).toBe(true);
    expect(JSON.stringify(ai)).not.toContain('sk-preview');
  });

  it('drafts a scoped experiment without using AI even with a provider key stored', async () => {
    const scope = { instrumentType: 'EQUITY', region: 'USA', delay: 1, universe: 'TOP3000' };
    const draft = await previewApi.quotaExperiment('Low-turnover fundamental alphas', scope, 7);
    expect(draft.plan.estimatedSims).toBe(7);
    expect(draft.plan.campaigns[0].spec).toMatchObject({ scope, useAi: false, waveSize: 5, budget: { aiTokens: 0 } });
  });

  it('keeps a stopped mission stopped and permanently removes it through Trash', async () => {
    const { mission } = await previewApi.missionPlan('Single-field price momentum, 30 sims');
    await previewApi.missionStart(mission.id);
    await previewApi.missionAction(mission.id, 'stop');
    await expect(previewApi.missionAction(mission.id, 'resume')).rejects.toMatchObject({ kind: 'store' });
    await expect(previewApi.missionStart(mission.id)).rejects.toMatchObject({ kind: 'store' });
    const stopped = await previewApi.missionDetail(mission.id);
    expect(stopped.mission.status).toBe('stopped');
    expect(stopped.campaigns.every(({ campaign }) => campaign.status === 'stopped')).toBe(true);
    await previewApi.missionAction(mission.id, 'delete');
    const trashed = await previewApi.researchOverview();
    expect(trashed.missions.some((m) => m.id === mission.id)).toBe(false);
    expect(trashed.trash.some((m) => m.id === mission.id)).toBe(true);
    await previewApi.missionAction(mission.id, 'purge');
    expect((await previewApi.researchOverview()).trash.some((m) => m.id === mission.id)).toBe(false);
    await expect(previewApi.missionDetail(mission.id)).rejects.toMatchObject({ kind: 'store' });
  });

  it('opens a stored trial and its structured settings from the shared experiment list', async () => {
    const [row] = await previewApi.experiments();
    expect(row).toBeDefined();
    const view = await previewApi.experiment(row.id);
    expect(view?.trials[0].settings).toMatchObject({ region: expect.any(String), delay: expect.any(Number) });
    expect((await previewApi.experiment(view!.trials[0].id))?.summary.id).toBe(row.id);
  });
});

describe('browser preview of Osmosis', () => {
  it('compares every method, saves a plan, dry-runs and applies it', async () => {
    const [scope] = await previewApi.osmosisScopes();
    const view = await previewApi.osmosisCompare(scope.scope, null, false);
    expect(view.comparison.results).toHaveLength(8);
    for (const r of view.comparison.results) {
      expect(r.allocation!.points.reduce((s, [, p]) => s + p, 0)).toBe(100_000);
    }
    expect(view.comparison.recommended).not.toBeNull();
    const id = await previewApi.osmosisSavePlan(scope.scope, view.comparison.recommended!, null);
    await expect(previewApi.osmosisApply(id, false)).rejects.toMatchObject({ kind: 'invalid' });
    const dry = await previewApi.osmosisApply(id, true);
    expect(dry.dryRun).toBe(true);
    expect(dry.patched).toBe(0);
    expect(dry.totalAfter).toBe(100_000);
    const applied = await previewApi.osmosisApply(id, false);
    expect(applied.verified).toBe(true);
    expect(applied.cleared).toBe(dry.othersHolding.length);
    expect(applied.patched).toBe(dry.changes.length);
    expect(applied.patched).toBe(applied.cleared + applied.set);
    expect((await previewApi.osmosisApply(id, true)).holding.reduce((n, [, p]) => n + p, 0)).toBe(100_000);
    await expect(previewApi.osmosisDeletePlan(id)).rejects.toMatchObject({ kind: 'store' });
  });
});

describe('browser preview of the Data screen', () => {
  it('learns what the account may use, then syncs everything in the background', async () => {
    const first = await previewApi.dataOverview();
    expect(first.access).toEqual([]);
    expect(await previewApi.settingsForm({})).toBeNull();
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      const ids = await previewApi.syncEverything(true);
      expect(ids).toHaveLength(5);
      expect(await previewApi.syncEverything(true)).toEqual(ids);
      // Each job takes a few seconds of (fake) time; one runs at a time.
      for (let i = 0; i < 14; i++) {
        vi.setSystemTime(Date.now() + 2_000);
        await previewApi.dataOverview();
      }
      const o = await previewApi.dataOverview();
      expect(o.jobs.filter((t) => ids.includes(t.id)).every((t) => t.state === 'done')).toBe(true);
      expect(new Set(o.access.map((a) => a.region))).toEqual(new Set(['USA', 'EUR', 'ASI']));
      expect(o.scopes.every((s) => s.datasets > 0 && s.fields > 0)).toBe(true);
      expect(o.pnl.withSeries).toBe(o.alphas);
      // The settings form follows the account: EUR offers COUNTRY, ASI has one universe.
      const eur = await previewApi.settingsForm({ region: 'EUR' });
      expect(eur?.fields.find((f) => f.name === 'neutralization')?.choices.map((c) => c.value)).toContain('COUNTRY');
      expect((await previewApi.settingsForm({ region: 'ASI' }))?.universes).toEqual(['MINVOL1M']);
      // A scope the account lacks is refused; a slice of alphas is queued as its own job.
      await expect(previewApi.syncQueue({ job: 'catalog', scopes: [{ instrumentType: 'EQUITY', region: 'JPN', delay: 1, universe: 'TOP500' }], fields: false, mode: { kind: 'all' }, datasets: [] })).rejects.toMatchObject({ kind: 'invalid' });
      const slice = await previewApi.syncQueue({ job: 'alphas', full: true, scope: { region: 'EUR' } });
      await previewApi.taskAction(slice, 'pause');
      expect((await previewApi.dataOverview()).jobs.find((t) => t.id === slice)?.state).toBe('paused');
      await previewApi.taskAction(slice, 'delete');
      expect((await previewApi.dataOverview()).jobs.some((t) => t.id === slice)).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('browser preview of Race Control', () => {
  it('simulates from the Workbench, reuses repeats and submits only after the review', async () => {
    const form = await previewApi.settingsForm({ region: 'USA' });
    expect(form).not.toBeNull();
    const settings: SimSettings = snap(form!, null);
    expect(settings.region).toBe('USA');
    expect(form!.fields.find((f) => f.name === 'neutralization')!.choices.map((c) => c.value)).toContain(settings.neutralization);
    const notices: Notice[] = [];
    const stop = await previewApi.onNotice((n) => notices.push(n));
    const pf = await previewApi.simPreflight({ expression: 'rank(ts_mean(returns, 21))', settings });
    expect(pf.cost).toBe(1);
    // Batches of four, every finished batch announced (any Sharpe above zero).
    const c = await previewApi.concurrencyGet();
    expect(c.batchSize).toBe(10);
    await previewApi.concurrencySet({ limit: c.limit, superLimit: c.superLimit, agnosticLimit: c.agnosticLimit, lanes: c.lanes, agentsTune: c.agentsTune, batchSize: 4, noticeSharpe: 0 });
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      const queued = await previewApi.simQueue(['rank(ts_mean(returns, 21))', ...windowVariants('rank(ts_mean(returns, 21))')].map((expression) => ({ expression, settings })), false);
      expect(queued).toHaveLength(3);
      expect(queued.every((q) => q.trialId)).toBe(true);
      await previewApi.simQueue([3, 7, 14, 30, 60, 90, 120, 200].map((w) => ({ expression: `-rank(ts_delta(close, ${w}))`, settings })), false);
      const again = await previewApi.simQueue([{ expression: 'rank( ts_mean(returns, 21) )', settings }], false);
      expect(again[0].reused?.kind).toBe('trial');
      vi.setSystemTime(Date.now() + 5_000);
      const o = await previewApi.queueOverview();
      expect(o.trials.slice(0, 3).every((t) => t.state === 'done' && t.sharpe !== null)).toBe(true);
      // 3 in one batch, then 8 in two of four: one notice per finished batch.
      expect(o.jobs.filter((j) => j.manual).map((j) => j.simulations).sort()).toEqual([3, 4, 4]);
      expect(notices.filter((n) => n.kind === 'batch')).toHaveLength(3);
      await previewApi.concurrencySet({ limit: c.limit, superLimit: c.superLimit, agnosticLimit: c.agnosticLimit, lanes: c.lanes, agentsTune: c.agentsTune, batchSize: 10, noticeSharpe: 1.25 });
      let submitted = false;
      for (const t of o.trials.filter((x) => x.state === 'done')) {
        const a = t.alphaId!;
        await expect(previewApi.submissionSubmit(a, true)).rejects.toMatchObject({ kind: 'invalid' });
        for (const step of ['checks', 'self', 'prod', 'merged'] as const) await previewApi.submissionFetch(a, step);
        let r = await previewApi.submissionReview(a);
        expect(r.checklist).toHaveLength(11);
        const brainOk = r.checklist.filter((c) => c.step).every((c) => c.state === 'pass' || c.state === 'warn');
        if (!brainOk) continue;
        // The research record is still open (no hypothesis, robustness not run); each item can be
        // accepted with a written reason, BRAIN's own checks cannot.
        expect(r.ready).toBe(false);
        await expect(previewApi.submissionWaive(a, 'checks', 'trust me')).rejects.toMatchObject({ kind: 'invalid' });
        await expect(previewApi.submissionWaive(a, 'deflated', ' ')).rejects.toMatchObject({ kind: 'invalid' });
        for (const c of r.checklist.filter((x) => x.required && (x.state === 'fail' || x.state === 'pending'))) {
          expect(c.waivable).toBe(true);
          r = await previewApi.submissionWaive(a, c.key, 'test: accepted as it is');
        }
        expect(r.checklist.find((c) => c.key === 'hypothesis')?.waiver?.reason).toBe('test: accepted as it is');
        if (!r.ready) continue;
        await expect(previewApi.submissionSubmit(a, false)).rejects.toMatchObject({ kind: 'invalid' });
        const s = await previewApi.submissionSubmit(a, true);
        expect(s.outcome.outcome).toBe('submitted');
        expect(s.review.status).toBe('ACTIVE');
        submitted = true;
        break;
      }
      expect(submitted).toBe(true);
      expect(notices.some((n) => n.kind === 'submitted')).toBe(true);
    } finally {
      vi.useRealTimers();
      stop();
    }
  });

  it('gives each alpha type its own settings and checks both parts of a SuperAlpha', async () => {
    const regular = await previewApi.settingsForm({ region: 'USA' });
    const sup = await previewApi.settingsForm({ region: 'USA', alphaType: 'SUPER' });
    expect(regular!.alphaType).toBe('REGULAR');
    expect(sup!.alphaType).toBe('SUPER');
    expect(regular!.fields.some((f) => f.name === 'selectionLimit')).toBe(false);
    expect(sup!.fields.some((f) => f.name === 'selectionLimit')).toBe(true);
    const settings = snap(sup!, null);
    expect(settings.selectionLimit).toBe(10);
    // A regular form drops the SuperAlpha-only settings again.
    expect(snap(regular!, settings).selectionLimit).toBeUndefined();

    const half = await previewApi.simPreflight({ kind: 'SUPER', expression: '', selection: 'rank(-self_corr)', combo: '', settings });
    expect(half.simulatable).toBe(false);
    expect(half.parts.map((p) => p.part)).toEqual(['selection', 'combo']);
    expect(half.parts[1].firstError).toBe('the combo expression is empty');
    const req = { kind: 'SUPER' as const, expression: '', selection: 'rank(-self_corr)', combo: 'generate_stats(alpha)', settings };
    const pf = await previewApi.simPreflight(req);
    expect(pf.simulatable && pf.cost === 1).toBe(true);
    const [q] = await previewApi.simQueue([req], false);
    expect(q.trialId).not.toBeNull();
    const o = await previewApi.queueOverview();
    expect(o.trials.find((t) => t.id === q.trialId)!.kind).toBe('SUPER');
    expect((await previewApi.simPreflight(req)).duplicate).not.toBeNull();
  });

  it('moves windows to their neighbours for a plateau check', () => {
    expect(windowVariants('rank(ts_mean(close, 21)) /* 21 */')).toEqual(['rank(ts_mean(close, 10)) /* 21 */', 'rank(ts_mean(close, 42)) /* 21 */']);
    expect(windowVariants('rank(close)')).toEqual([]);
    expect(windowVariants('ts_corr(close, volume, 5) - ts_mean(returns, 252)')).toEqual(['ts_corr(close, volume, 10) - ts_mean(returns, 252)', 'ts_corr(close, volume, 5) - ts_mean(returns, 126)']);
  });
});

describe('browser preview of the agents', () => {
  it('sets up providers, routes roles, edits charters, and runs an autopilot that talks on the board', async () => {
    let ai = await previewApi.aiOverview();
    expect(ai.presets.length).toBeGreaterThanOrEqual(10);
    expect(Object.keys(ai.charters)).toHaveLength(7);
    ai = await previewApi.aiSave({ ...ai.settings, providers: [{ id: 'oa', preset: 'openai', baseUrl: null, jsonSchema: null, local: null, enabled: true }] });
    expect(ai.providers.some((p) => p.config.id === 'oa' && !p.keyStored)).toBe(true);
    ai = await previewApi.aiSetKey('oa', 'sk-oa');
    expect(JSON.stringify(ai)).not.toContain('sk-oa');
    ai = await previewApi.aiSaveRole({ role: 'scrutineer', enabled: true, provider: 'oa', model: null, budget: null });
    expect(ai.roles.find((r) => r.role === 'scrutineer')?.provider).toBe('oa');
    await expect(previewApi.aiSaveRole({ role: 'scribe', enabled: true, provider: 'nope', model: null, budget: null })).rejects.toBeTruthy();
    const engineer = { ...ai.charters.engineer, goal: 'Only analyst revision ideas.' };
    ai = await previewApi.aiCharterSave('engineer', engineer);
    expect(ai.charters.engineer.goal).toBe('Only analyst revision ideas.');
    await expect(previewApi.aiCharterSave('engineer', { ...engineer, tools: ['submit'] })).rejects.toBeTruthy();
    ai = await previewApi.aiCharterSave('engineer', null);
    expect(ai.charters.engineer.goal).not.toBe('Only analyst revision ideas.');

    const charter = {
      goal: 'USA alphas', targetShortlisted: 1000, maxSims: 40, simsPerMission: 20, simsPerDay: 1000, maxMissions: 2, maxHours: 24,
      maxAiTokens: 0, stopAfterDryMissions: 5, regions: ['USA'], categories: ['fundamental'], dataStrategies: [], sources: null, structures: [], useAi: false,
    };
    await expect(previewApi.autopilotSave(null, 'bad', { ...charter, maxSims: 5 })).rejects.toBeTruthy();
    const made = await previewApi.autopilotSave(null, 'USA run', charter);
    expect(made.autopilot.status).toBe('draft');
    await previewApi.autopilotAction(made.autopilot.id, 'start');
    let st = made;
    for (let i = 0; i < 100 && (st.autopilot.status === 'running' || i === 0); i++) {
      await new Promise((r) => setTimeout(r, 300));
      st = await previewApi.autopilotGet(made.autopilot.id);
    }
    expect(st.autopilot.status).toBe('completed');
    expect(st.missions).toHaveLength(2);
    expect(st.autopilot.stopReason).toContain('missions done');
    const board = await previewApi.crewMessages(made.autopilot.id, 100);
    expect(board[0].kind).toBe('brief');
    expect(board.at(-1)?.kind).toBe('stop');
    const after = await previewApi.crewNote({ thread: made.autopilot.id, to: 'strategist', text: 'prefer analyst data' });
    expect(after.at(-1)?.fromRole).toBe('you');
    expect((await previewApi.crewThreads()).some((t) => t.kind === 'autopilot')).toBe(true);
  }, 45_000);
});

describe('browser preview of the Template Studio', () => {
  it('fills templates by hand or by strategy, runs them, saves and learns', async () => {
    const lib = await previewApi.templateLibrary();
    expect(lib.some((t) => t.template.origin === 'learned')).toBe(true);
    const reversal = lib.find((t) => t.template.id === 'sf-reversal')!;
    expect(reversal.slots.map((s) => s.kind)).toEqual(['field', 'window']);
    const form = await previewApi.settingsForm({ region: 'USA' });
    const settings = snap(form!, null);

    // By hand: two fields × three windows.
    const byHand = await previewApi.templateFill({ templateId: 'sf-reversal', settings, fill: { mode: 'manual', values: { f1: ['close', 'assets'] } }, count: 20 });
    expect(byHand).toHaveLength(6);
    expect(byHand.every((i) => i.preflight.simulatable)).toBe(true);
    await expect(previewApi.templateFill({ templateId: 'sf-reversal', settings, fill: { mode: 'manual', values: {} }, count: 5 })).rejects.toMatchObject({ kind: 'invalid' });

    // Chosen by value score: two fields of one dataset for a ratio.
    const auto = await previewApi.templateFill({ templateId: 'sd-ratio', settings, fill: { mode: 'auto', strategy: 'valueScore', categories: [], datasets: [] }, count: 4 });
    expect(auto.length).toBeGreaterThan(0);
    expect(auto.every((i) => i.fields.length === 2 && i.category === 'fundamental')).toBe(true);

    // Data you chose: one dataset (in capitals) for a two-dataset template fills from it alone.
    const ds = await previewApi.templateFill({ templateId: 'cd-confirmed', settings, fill: { mode: 'auto', strategy: 'balanced', categories: [], datasets: ['FUNDAMENTAL6'] }, count: 6 });
    expect(ds.length).toBeGreaterThan(0);
    expect(ds.every((i) => i.category === 'fundamental' && i.fields.every((f) => f !== 'close' && f !== 'returns'))).toBe(true);
    await expect(previewApi.templateFill({ templateId: 'cd-confirmed', settings, fill: { mode: 'auto', strategy: 'balanced', categories: [], datasets: ['nosuch'] }, count: 2 })).rejects.toMatchObject({ kind: 'invalid' });

    // Runs count for the template.
    const before = reversal.stats.tries;
    const q = await previewApi.templateRun({ templateId: 'sf-reversal', settings, instances: byHand.slice(0, 2).map((i) => ({ expression: i.expression, bindings: i.bindings, category: i.category })) });
    expect(q.filter((x) => x.trialId)).toHaveLength(2);
    const after = (await previewApi.templateLibrary()).find((t) => t.template.id === 'sf-reversal')!;
    expect(after.stats.tries).toBe(before + 2);
    expect((await previewApi.queueOverview()).trials[0].label).toBe('template · Short-term reversal');

    // Any expression becomes a template, then yours.
    const t = await previewApi.templateTemplatize('rank(ts_delta(close, 21) / ts_mean(assets, 63))');
    expect(t.template).toBe('rank(ts_delta({f1}, {w}) / ts_mean({f2}, {w2}))');
    expect(t.structure).toBe('crossDataset');
    const mine = await previewApi.templateSave({ name: 'Momentum per asset', template: t.template, rationale: 'Growth that is efficient.', structure: t.structure });
    expect(mine.origin).toBe('yours');
    expect((await previewApi.templateLibrary()).some((x) => x.template.id === mine.id)).toBe(true);
    await expect(previewApi.templateSave({ name: 'x', template: 'rank(close)', rationale: '' })).rejects.toMatchObject({ kind: 'invalid' });
    expect(await previewApi.templateDelete(mine.id)).toBe(true);

    // A campaign of chosen templates.
    expect(await previewApi.templateCampaign({ templateIds: ['sf-reversal', 'sd-ratio'], settings, strategy: 'leastCrowded', categories: [], datasets: [], sims: 40, useAi: false })).toMatch(/^MIS/);
  });
});

describe('browser preview of the research ledger', () => {
  it('writes, seals and judges a hypothesis, counts every try and files loose trials', async () => {
    const form = await previewApi.settingsForm({ region: 'USA' });
    const settings: SimSettings = snap(form!, null);
    const start = await previewApi.ledgerOverview();
    expect(start.hypotheses.length).toBeGreaterThan(0);

    // A draft cannot be sealed until the plan says how it will be judged.
    const draft = await previewApi.ledgerCreate({ ...EMPTY_DRAFT, title: 'Volume shocks reverse', idea: 'Unusual volume days reverse.' });
    expect(draft.hypothesis.status).toBe('draft');
    expect(draft.missingForSeal).toEqual(['mechanism', 'kill criteria', 'simulation budget', 'expected sign']);
    await expect(previewApi.ledgerSeal(draft.hypothesis.id, '')).rejects.toMatchObject({ kind: 'invalid' });
    await expect(previewApi.ledgerDecide(draft.hypothesis.id, 'killed', 'no', [])).rejects.toMatchObject({ kind: 'refused' });
    const plan = { ...EMPTY_DRAFT, title: 'Volume shocks reverse', idea: 'Unusual volume days reverse.', mechanism: 'Liquidity demand pushes prices away from value.', killCriteria: 'Deflated Sharpe under 0.5 after the budget.', budgetSims: 2, expectedSign: -1, testPeriod: '2022-01-01..2024-01-01' };
    const ready = await previewApi.ledgerUpdate(draft.hypothesis.id, plan);
    expect(ready.missingForSeal).toEqual([]);
    const sealed = await previewApi.ledgerSeal(draft.hypothesis.id, 'Written before simulating.');
    expect(sealed.hypothesis.status).toBe('active');
    expect(sealed.decisions.map((d) => d.kind)).toEqual(['seal']);
    await expect(previewApi.ledgerUpdate(draft.hypothesis.id, { ...plan, budgetSims: 50 })).rejects.toMatchObject({ kind: 'refused' });

    // Simulations under it count against its budget; the pre-flight says where it stands.
    const id = draft.hypothesis.id;
    const pf = await previewApi.simPreflight({ expression: '-rank(ts_delta(volume, 3))', settings, hypothesisId: id });
    expect(pf.hypothesis).toMatchObject({ id, sealed: true, used: 0, budget: 2, refused: null });
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      await previewApi.simQueue([3, 5, 8].map((w) => ({ expression: `-rank(ts_delta(volume, ${w}))`, settings, hypothesisId: id })), false);
      await previewApi.simQueue([{ expression: 'rank(ts_mean(volume, 77))', settings }], false);
      vi.setSystemTime(Date.now() + 5_000);
      await previewApi.queueOverview();
    } finally {
      vi.useRealTimers();
    }
    let view = await previewApi.ledgerHypothesis(id);
    expect(view.counts.total).toBe(3);
    expect(view.overBudget).toBe(true);
    expect(view.integrity?.attempts).toBe(3);
    expect(view.integrity!.luckBenchmark).toBeGreaterThan(0);

    // Looking at the held-out period is on the record; later trials are marked.
    await expect(previewApi.ledgerUnseal(id, ' ')).rejects.toMatchObject({ kind: 'invalid' });
    view = await previewApi.ledgerUnseal(id, 'Checking 2022–2023 before graduating.');
    expect(view.hypothesis.unsealedAt).not.toBeNull();
    await expect(previewApi.ledgerUnseal(id, 'again')).rejects.toMatchObject({ kind: 'refused' });

    // A loose trial is filed under it once, for good.
    const loose = (await previewApi.ledgerUnfiled(100)).find((t) => t.expression === 'rank(ts_mean(volume, 77), rate=2)');
    expect(loose).toBeDefined();
    expect(await previewApi.ledgerFile([loose!.id], id, 'Same idea')).toBe(1);
    await expect(previewApi.ledgerFile([loose!.id], id, 'again')).rejects.toMatchObject({ kind: 'refused' });
    view = await previewApi.ledgerHypothesis(id);
    expect(view.trials.find((t) => t.id === loose!.id)).toMatchObject({ filed: true, postUnseal: false });

    // Decisions need a reason, and a killed hypothesis takes no new trials.
    await expect(previewApi.ledgerDecide(id, 'killed', ' ', [])).rejects.toMatchObject({ kind: 'invalid' });
    view = await previewApi.ledgerDecide(id, 'killed', 'Deflated Sharpe stayed under 0.5.', []);
    expect(view.hypothesis.status).toBe('killed');
    const refused = await previewApi.simPreflight({ expression: '-rank(ts_delta(volume, 4))', settings, hypothesisId: id });
    expect(refused.hypothesis?.refused).toMatch(/killed/);
    expect(refused.settingsProblems.some((p) => p.includes('killed'))).toBe(true);
    await expect(previewApi.simQueue([{ expression: '-rank(ts_delta(volume, 4))', settings, hypothesisId: id }], false)).rejects.toMatchObject({ kind: 'refused' });
    await expect(previewApi.ledgerDelete(id)).rejects.toMatchObject({ kind: 'refused' });

    // Notes, and a scratch draft for a quick idea that can be deleted while empty.
    view = await previewApi.ledgerNote(id, 'Try a slower smoother next time.');
    expect(view.notes[0].body).toBe('Try a slower smoother next time.');
    const scratch = await previewApi.ledgerScratch();
    expect(scratch.hypothesis.title).toMatch(/^Scratch · \d{4}-\d{2}-\d{2}$/);
    await previewApi.ledgerDelete(scratch.hypothesis.id);
    expect((await previewApi.ledgerOverview()).hypotheses.some((c) => c.hypothesis.id === scratch.hypothesis.id)).toBe(false);
  });
});

describe('browser preview of the robustness instruments', () => {
  it('says what each instrument costs, runs them, and judges the results', async () => {
    await previewApi.syncAlphas(false);
    const a = 'PRV00000';
    const r = await previewApi.robustness(a);
    expect(r.instruments.map((i) => i.instrument)).toEqual(['plateau', 'ablation', 'neutralization', 'universe', 'decay', 'truncation', 'rank', 'delay', 'region']);
    expect(r.cost).toBe(r.instruments.reduce((n, i) => n + i.cost, 0));
    const plateau = r.instruments.find((i) => i.instrument === 'plateau')!;
    expect(plateau.variants.map((v) => v.label)).toEqual(['window 5 → 10']);
    expect(plateau.verdict.state).toBe('pending');
    expect(r.instruments.find((i) => i.instrument === 'universe')!.variants.every((v) => v.threshold != null)).toBe(true);
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      const run = await previewApi.robustnessRun(a, ['plateau', 'universe']);
      expect(run.cost).toBe(r.cost - plateau.cost - r.instruments.find((i) => i.instrument === 'universe')!.cost);
      vi.setSystemTime(Date.now() + 5_000);
      const after = await previewApi.robustness(a);
      expect(after.instruments.find((i) => i.instrument === 'plateau')!.verdict.detail).toMatch(/^plateau score/);
      expect(after.instruments.find((i) => i.instrument === 'rank')!.verdict.state).toBe('skip');
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('browser preview of data intelligence', () => {
  it('lists datasets, opens one with families and pyramids, measures a field, and watches removals', async () => {
    const cards = await previewApi.datasetsOverview();
    expect(cards.map((c) => c.id)).toContain('option9');
    expect(cards.find((c) => c.id === 'pv1')!.usedByMe).toBeGreaterThan(0);
    expect(cards.find((c) => c.id === 'option9')!.newFields).toBe(1);
    const page = await previewApi.datasetPage('option9');
    expect(page.families.map((f) => f.stem)).toEqual(['iv_call_#', 'iv_put_#']);
    expect(page.pyramids.every((p) => p.category === 'option')).toBe(true);
    await expect(previewApi.datasetPage('nope')).rejects.toMatchObject({ kind: 'notFound' });

    const scope = 'EQUITY·USA·1·TOP3000';
    const before = await previewApi.fieldDossier('est_eps', scope);
    expect(before.quickCost).toBe(2);
    expect(before.frequency).toBeNull();
    await expect(previewApi.fieldProbe('industry', scope, false)).rejects.toMatchObject({ kind: 'invalid' });
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      const queued = await previewApi.fieldProbe('est_eps', scope, false);
      expect(queued.quickCost).toBe(0);
      expect(queued.fullCost).toBe(2);
      vi.setSystemTime(Date.now() + 5_000);
      const after = await previewApi.fieldDossier('est_eps', scope);
      expect(after.frequency).toBe('daily or weekly');
      expect(after.windows).toBe('5–63');
    } finally {
      vi.useRealTimers();
    }
    const plan = await previewApi.datasetProbePlan('option9', scope);
    expect(plan.represented).toBe(3);
    expect(plan.fields).toEqual(['iv_call_30', 'iv_put_30']);
    expect(await previewApi.datasetProbe('option9', scope)).toBe(4);
    expect((await previewApi.datasetProbePlan('option9', scope)).cost).toBe(0);

    expect((await previewApi.catalogChanges(7)).length).toBeGreaterThan(0);
    const watch = await previewApi.decommissionWatch();
    expect(watch.atRisk[0].status).toBe('ACTIVE');
  });
});

describe('browser preview of the rulebook and the Setup Sheet', () => {
  it('flags what BRAIN contradicts, keeps edits with reasons, and decides the experiment by its rule', async () => {
    const v = await previewApi.rulebookView();
    expect(v.stale.map((s) => s.id)).toEqual(['sharpe.d1.consultant']);
    const fixed = await previewApi.ruleEdit('sharpe.d1.consultant', 1.59, "BRAIN's check says 1.59");
    expect(fixed.stale).toEqual([]);
    expect(fixed.edits[0].reason).toBe("BRAIN's check says 1.59");
    await expect(previewApi.ruleEdit('nope', 1, '')).rejects.toMatchObject({ kind: 'invalid' });
    await expect(previewApi.ruleEdit('sharpe.d1', 'x', '')).rejects.toMatchObject({ kind: 'invalid' });
    expect((await previewApi.ruleEdit('sharpe.d1.consultant', null, 'reset')).stale).toHaveLength(1);
    expect(await previewApi.rulebookExport()).toContain('version =');

    const scope = 'EQUITY·USA·1·TOP3000';
    const sheet = await previewApi.setupSheet('fundamental6', scope);
    const neutral = sheet.rows.find((r) => r.setting === 'neutralization')!;
    expect(neutral.value).toBe('INDUSTRY');
    expect(neutral.basis).toEqual(['PRIOR']);
    expect(sheet.experiment!.cost).toBe(8);
    expect(sheet.dontTune.some((d) => d.startsWith('decay'))).toBe(true);
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      expect((await previewApi.advisorRun('fundamental6', scope)).experiment!.cost).toBe(0);
      vi.setSystemTime(Date.now() + 5_000);
      const after = await previewApi.setupSheet('fundamental6', scope);
      expect(after.experiment!.decision).not.toBeNull();
      expect(after.rows.find((r) => r.setting === 'neutralization')!.basis).toContain('TESTED');
    } finally {
      vi.useRealTimers();
    }
    const eur = await previewApi.setupSheet('fundamental6', 'EQUITY·EUR·1·TOP2500');
    expect(eur.rows.find((r) => r.setting === 'neutralization')!.value).toBe('COUNTRY');
    const t = await previewApi.transferStudy('EQUITY·USA·1·TOP3000', 'EQUITY·EUR·1·TOP2500');
    expect(t.both).toBeGreaterThan(0);
  });
});

describe('the email on screen', () => {
  it('is masked everywhere and the remembered account signs in as it is shown', async () => {
    const { maskEmail } = await import('../src/lib/mask');
    expect(maskEmail('edrinveyl@gmail.com')).toBe('ed•••l@g•••.com');
    expect(maskEmail(maskEmail('edrinveyl@gmail.com'))).toBe('ed•••l@g•••.com');
    const active = await previewApi.signIn('researcher@example.com', 'preview', true);
    expect(active.state === 'active' && active.email).toBe('re•••r@e•••.com');
    const out = await previewApi.signOut(false);
    expect(out).toEqual({ state: 'signedOut', email: 're•••r@e•••.com' });
    expect((await previewApi.signIn('re•••r@e•••.com', 'preview', true)).state).toBe('active');
  });
});

describe('browser preview of SPC prompts', () => {
  it('writes, runs, checks and lays out a prompt, and never keeps the same one twice', async () => {
    const { isinOk } = await import('../src/ipc/previewSpc');
    for (const good of ['US0378331005', 'US5949181045', 'US67066G1040', 'US88160R1014', 'US4581401001', 'DE0007164600', 'GB0002634946', 'JP3633400001']) expect(isinOk(good)).toBe(true);
    expect(isinOk('US0378331006')).toBe(false);
    await previewApi.signIn('researcher@example.com', 'preview', true);
    const g = await previewApi.spcGenerate('', 'EMEA', 'Industrials');
    expect(g.prompt.region).toBe('EMEA');
    expect(g.statesFormat).toBe(true);
    const run = await previewApi.spcRun(g.prompt.id, true);
    expect(run.check?.problems).toEqual([]);
    expect(run.prompt.status).toBe('tested');
    expect(run.prompt.model).toBe('Claude');
    expect(run.check?.json.startsWith('[')).toBe(true);
    expect(run.lastRun?.searched).toBe(true);
    expect(run.instruments.every((i) => i.sector)).toBe(true);
    expect(run.segments).toContain('Industrials');
    const verified = await previewApi.spcVerify(g.prompt.id);
    expect(verified.instruments.every((i) => i.listing === 'listed')).toBe(true);
    const kept = await previewApi.spcDropUnlisted(g.prompt.id);
    expect(kept.instruments.length).toBe(run.instruments.length);
    await expect(previewApi.spcSave({ name: 'copy', thesis: '', promptText: g.prompt.promptText, region: null, sector: null, frequency: 'Weekly', weight: 0.5 })).rejects.toMatchObject({ kind: 'invalid' });
    const bad = await previewApi.spcCheck(g.prompt.id, '[{"company_name":"X","ticker":"X","isin":"US0378331006","mic":"NASDAQ","confidence_score":2,"investment_horizon":1.5,"return_prediction":-1}]', null, null);
    expect(bad.check?.problems.length).toBe(5);
    const empty = await previewApi.spcCheck(g.prompt.id, '[]', null, null);
    expect(empty.check?.problems[0]).toContain('zero positions');
    expect(empty.prompt.status).toBe('draft');
    expect((await previewApi.spcMark(g.prompt.id, true)).prompt.status).toBe('submitted');
    const o = await previewApi.spcOverview();
    expect(o.prompts.length).toBeGreaterThan(0);
    await previewApi.spcDelete(g.prompt.id);
  });
});
