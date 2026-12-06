// Browser preview of the research tools: the Operator Ladder (rungs from a small operator list,
// judged from the preview's simulated trials), your operators' standing and the quarter's audit,
// Your record, the Untapped Fields finder, the Power Pool picker, the Osmosis frontier and Genius
// snapshots. Everything is made up from the preview's alphas; the desktop app reads your store.

import { PREVIEW_POOL } from './previewTemplates';
import type { AlphaRow, Api, AuditedOperator, Frontier, FoundField, GeniusSnapshot, HarvestAction, HarvestItem, LadderSkipped, ManualTrial, MarketRecord, PowerPoolCandidate, PowerPoolTagged, RecordStat, Rung, RungItem, TrialJudged } from './types';

type ToolsApi = Pick<Api, 'ladderRung' | 'ladderJudge' | 'operatorStanding' | 'yourRecord' | 'harvest' | 'harvestCorrelation' | 'untappedFields' | 'powerPool' | 'powerPoolReview' | 'osmosisFrontier' | 'geniusHistory'>;

/** Single-input operators as the preview's account lists them: name, category, how it takes a field. */
const OPS: { name: string; category: string; build: (x: string, d: number, g: string) => string; windowed: boolean }[] = [
  { name: 'rank', category: 'Cross Sectional', build: (x) => `rank(${x})`, windowed: false },
  { name: 'zscore', category: 'Cross Sectional', build: (x) => `zscore(${x})`, windowed: false },
  { name: 'winsorize', category: 'Cross Sectional', build: (x) => `winsorize(${x}, std=4)`, windowed: false },
  { name: 'ts_mean', category: 'Time Series', build: (x, d) => `ts_mean(${x}, ${d})`, windowed: true },
  { name: 'ts_rank', category: 'Time Series', build: (x, d) => `ts_rank(${x}, ${d}, constant=0)`, windowed: true },
  { name: 'ts_delta', category: 'Time Series', build: (x, d) => `ts_delta(${x}, ${d})`, windowed: true },
  { name: 'ts_zscore', category: 'Time Series', build: (x, d) => `ts_zscore(${x}, ${d})`, windowed: true },
  { name: 'ts_std_dev', category: 'Time Series', build: (x, d) => `ts_std_dev(${x}, ${d})`, windowed: true },
  { name: 'ts_av_diff', category: 'Time Series', build: (x, d) => `ts_av_diff(${x}, ${d})`, windowed: true },
  // ts_decay_linear is blacklisted from alpha creation, so the ladder never builds it.
  { name: 'ts_backfill', category: 'Time Series', build: (x, d) => `ts_backfill(${x}, ${d}, k=1)`, windowed: true },
  { name: 'group_rank', category: 'Group', build: (x, _d, g) => `group_rank(${x}, ${g})`, windowed: false },
  { name: 'group_neutralize', category: 'Group', build: (x, _d, g) => `group_neutralize(${x}, ${g})`, windowed: false },
  { name: 'group_zscore', category: 'Group', build: (x, _d, g) => `group_zscore(${x}, ${g})`, windowed: false },
  { name: 'abs', category: 'Arithmetic', build: (x) => `abs(${x})`, windowed: false },
  { name: 'log', category: 'Arithmetic', build: (x) => `log(${x})`, windowed: false },
  { name: 'sign', category: 'Arithmetic', build: (x) => `sign(${x})`, windowed: false },
];
const NOT_SINGLE: LadderSkipped[] = [
  { operator: 'ts_corr', input: '(any)', reason: 'needs two or more data inputs (it combines alphas)' },
  { operator: 'add', input: '(any)', reason: 'needs two or more data inputs (it combines alphas)' },
  { operator: 'bucket', input: '(any)', reason: 'returns a group: it goes inside a group operator, not around an alpha' },
  { operator: 'vec_avg', input: '(any)', reason: 'a vector operator: it takes a vector field, not an alpha' },
];
const SLOW = /^(fnd|assets|sales|debt|operating_income)/;

const hash = (s: string) => {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return (h >>> 0) / 4294967296;
};

const stat = (value: string, n: number, base: number, os: boolean): RecordStat => {
  const fitness = base + (hash(value) - 0.5) * 0.6;
  const nOs = os ? Math.max(0, Math.floor(n / 2)) : 0;
  return { value, n, sharpe: fitness * 1.25, fitness, osSharpe: nOs >= 2 ? fitness * 0.9 : null, nOs, score: (Math.min(5, fitness) * n + base * 5) / (n + 5) };
};

export function previewTools(gate: () => void, alphas: () => AlphaRow[], trials: () => ManualTrial[]): ToolsApi {
  const usedThisQuarter = new Set(['rank', 'ts_mean', 'ts_delta', 'group_neutralize', 'ts_decay_linear']);
  return {
    async ladderRung(req) {
      gate();
      const spec = req.spec;
      let ops = OPS;
      const notes: string[] = [];
      if (spec.only.length) ops = OPS.filter((o) => spec.only.includes(o.name));
      else if (spec.operators === 'best') ops = OPS.filter((o) => ['rank', 'ts_rank', 'ts_zscore', 'group_rank', 'ts_mean', 'ts_av_diff'].includes(o.name));
      else if (spec.operators === 'usual') ops = OPS.filter((o) => ['rank', 'ts_mean', 'ts_delta', 'group_neutralize'].includes(o.name));
      else if (spec.operators === 'unused') {
        ops = OPS.filter((o) => !usedThisQuarter.has(o.name));
        notes.push(`${ops.length} operator(s) not used yet in 2026Q4`);
      }
      // Bred from your expression: fields swapped (slow ones get longer windows), operators renamed
      // within the chosen set, no more expressions than the set has operators.
      if (req.engineer && !req.wrap.length) {
        const eng = req.engineer;
        const original = eng.expression.trim();
        if (!original || (original.match(/\(/g) ?? []).length !== (original.match(/\)/g) ?? []).length) return { rung: 0, items: [], skipped: [], operators: ops.map((o) => o.name), notes: [original ? 'your expression does not compile here: unbalanced brackets' : 'write the expression to breed from'] };
        const own = PREVIEW_POOL.map((f) => f.id).filter((id) => new RegExp(`\\b${id}\\b`).test(original));
        const from = own[0] ?? original.match(/\(([a-z]\w*)/)?.[1] ?? 'close';
        const pool = (req.fields.length ? req.fields : PREVIEW_POOL.filter((f) => f.users === 0).map((f) => f.id)).filter((id) => id !== from && !own.includes(id));
        const cap = eng.sample ? Math.min(500, Math.max(1, eng.sample)) : Math.max(1, ops.length);
        // An explicit sample is not curated: candidates are shuffled and the first `cap` kept, so a
        // sample of N is N drawn at random. The generation buffer stays a little wider than cap so
        // enough survive dedup.
        const breadth = cap;
        const fieldKids = eng.fields
          ? pool.map((to) => {
              let e = original.replace(new RegExp(`\\b${from}\\b`, 'g'), to);
              const notes = [`${from} → ${to}`];
              if (eng.lookbacks && SLOW.test(to) && !SLOW.test(from)) {
                const changed: string[] = [];
                e = e.replace(/,\s*(\d+)\s*\)/g, (m, d) => (Number(d) < 63 ? (changed.push(`${d}→63`), ', 63)') : m));
                if (changed.length) notes.push(`lookbacks ${changed.join(', ')} for slow data`);
              }
              return { e, notes };
            })
          : [];
        const names = ops.map((o) => o.name);
        const swapOp = (e: string, k: number) => {
          const present = names.filter((n) => new RegExp(`\\b${n}\\(`).test(e));
          const target = present[k % Math.max(1, present.length)] ?? e.match(/^(\w+)\(/)?.[1];
          const choices = names.filter((n) => n !== target && (OPS.find((o) => o.name === n)?.windowed ?? false) === (OPS.find((o) => o.name === target)?.windowed ?? false));
          const to = choices[(k * 7 + eng.seed) % Math.max(1, choices.length)];
          return target && to ? { e: e.replace(new RegExp(`\\b${target}\\(`), `${to}(`), note: `${target} → ${to}` } : null;
        };
        const drafts: { e: string; notes: string[] }[] = [];
        if (eng.mode === 'one') {
          for (let i = 0; drafts.length < breadth * 2 && i < breadth * 2; i++) {
            if (fieldKids[i]) drafts.push(fieldKids[i]);
            const op = eng.operators ? swapOp(original, i) : null;
            if (op) drafts.push({ e: op.e, notes: [op.note] });
          }
        } else {
          const bases = fieldKids.length ? fieldKids : [{ e: original, notes: [] as string[] }];
          for (let i = 0; i < breadth * 2; i++) {
            const b = bases[i % bases.length];
            const op = eng.operators ? swapOp(b.e, i) : null;
            drafts.push(op ? { e: op.e, notes: [...b.notes, op.note] } : b);
          }
        }
        // An explicit sample draws at random: shuffle the candidates (deterministically by seed) so
        // the first `cap` kept are an unbiased N. Without a sample the default order is kept.
        if (eng.sample) drafts.sort((a, b) => hash(a.e + eng.seed) - hash(b.e + eng.seed));
        const items: RungItem[] = [];
        for (const d of drafts) {
          if (items.length >= cap || items.some((i) => i.expression === d.e) || d.e === original) continue;
          items.push({ expression: d.e, operator: 'genetic', category: null, input: original, window: null, parent: null, canonicalHash: `h${Math.round(hash(d.e) * 1e9)}`, familyHash: 'fgenetic', structure: 'singleField', fields: PREVIEW_POOL.map((f) => f.id).filter((id) => new RegExp(`\\b${id}\\b`).test(d.e)), note: d.notes.join('; ') });
        }
        // Spread the simulation order across fields and operators (the sample itself is already random).
        const bred = items.length;
        items.sort((a, b) => hash(a.canonicalHash + eng.seed) - hash(b.canonicalHash + eng.seed));
        const said = eng.sample
          ? bred < eng.sample
            ? `bred ${bred} from yours: no more could be made than that (you asked for ${eng.sample})`
            : `${bred} bred from yours, drawn at random (you asked for ${eng.sample})`
          : `bred ${bred} expression(s) from yours; at most ${cap}, as many as the chosen operators`;
        return { rung: 0, items, skipped: [], operators: names, notes: [...notes, said] };
      }
      const inputs = req.wrap.length
        ? req.wrap.map((id) => ({ expression: trials().find((t) => t.id === id)?.expression ?? '', parent: id })).filter((i) => i.expression)
        : req.fields.map((f) => ({ expression: f, parent: null as string | null }));
      if (!inputs.length) notes.push(req.wrap.length ? 'none of these trials has an expression to wrap' : 'choose one or more fields to start from');
      const items: RungItem[] = [];
      const skipped: LadderSkipped[] = [...NOT_SINGLE];
      for (const input of inputs) {
        if (input.expression === 'industry' || input.expression === 'sector') {
          skipped.push({ operator: '(every operator)', input: input.expression, reason: 'a group label: it groups, it is not data to transform' });
          continue;
        }
        // Rung 0 takes only fields no one uses yet.
        const known = PREVIEW_POOL.find((f) => f.id === input.expression);
        if (!input.parent && (!known || known.users > 0)) {
          skipped.push({ operator: '(every operator)', input: input.expression, reason: known ? `used by ${known.users} researcher(s): the Ladder takes only fields no one uses yet (a user or alpha count of 0)` : 'not among this scope’s fields, so how many use it is not known' });
          continue;
        }
        const slow = SLOW.test(input.expression) || (input.parent !== null && /fnd|assets|sales/.test(input.expression));
        const windows = spec.windows.length ? spec.windows : [slow ? 252 : 21];
        for (const o of ops) {
          for (const d of o.windowed ? windows : [windows[0]]) {
            if (slow && o.name === 'ts_delta' && d < 63) {
              skipped.push({ operator: o.name, input: input.expression, reason: `does not suit the data: a ${d}-day change of a quarterly figure is zero most days` });
              continue;
            }
            if (o.name === 'log' && input.parent) {
              skipped.push({ operator: 'log', input: input.expression, reason: 'does not suit the data: log of a value that can be negative' });
              continue;
            }
            const expression = o.build(input.expression, d, spec.group || 'subindustry');
            if (items.some((i) => i.expression === expression)) continue;
            items.push({ expression, operator: o.name, category: o.category, input: input.expression, window: o.windowed ? d : null, parent: input.parent, canonicalHash: `h${Math.round(hash(expression) * 1e9)}`, familyHash: `f${o.name}`, structure: 'singleField', fields: [input.expression.replace(/\W.*$/, '')], note: null });
          }
        }
      }
      // In a shuffled order (the same each time), as the core does: never operator after operator.
      items.sort((a, b) => hash(a.canonicalHash + req.rung) - hash(b.canonicalHash + req.rung));
      if (items.length > 1) notes.push('in a shuffled order, so no operator runs after the one before it');
      const r: Rung = { rung: req.rung, items, skipped, operators: ops.map((o) => o.name), notes };
      return r;
    },
    async ladderJudge(trialIds, spec) {
      gate();
      const rows: TrialJudged[] = trialIds.map((id) => {
        const t = trials().find((x) => x.id === id);
        const finite = (v: number | null | undefined) => (v != null && Number.isFinite(v) ? v : null);
        const sharpe = finite(t?.sharpe);
        const fitness = finite(t?.fitness);
        const unreliable = sharpe != null && Math.abs(sharpe) >= 5 ? `a Sharpe of ${Math.abs(sharpe).toFixed(2)} is too high to be real (stale or look-ahead data)` : null;
        const fails: string[] = [];
        if (sharpe != null && sharpe < 1.25) fails.push('LOW_SHARPE');
        if (fitness != null && fitness < 1) fails.push('LOW_FITNESS');
        if ((t?.turnover ?? 0) > 0.7) fails.push('HIGH_TURNOVER');
        const repair = !fails.length ? null : fitness != null && fitness < -0.5 ? 'sign: try reverse' : fails.includes('HIGH_TURNOVER') || (fails.includes('LOW_FITNESS') && (t?.turnover ?? 0) > 0.3) ? 'turnover: try smooth or longer' : 'weak: try neutralization or longer or shorter';
        // Ranked by absolute metrics: a strongly negative result counts as its negation.
        const reversed = sharpe != null && sharpe < 0;
        const s = sharpe == null ? null : Math.abs(sharpe);
        const f = fitness == null ? null : reversed ? -fitness : fitness;
        const expression = t?.expression ?? null;
        const signedExpression = expression == null ? null : reversed ? (/^[\w.]+\(.*\)$/.test(expression) ? `-${expression}` : `-(${expression})`) : expression;
        const passesSigned = (s ?? 0) >= 1.25 && (f ?? 0) >= 1 && (t?.turnover ?? 0) <= 0.7;
        return { trialId: id, state: t?.state ?? 'unknown', expression, alphaId: t?.alphaId ?? null, sharpe, fitness, turnover: t?.turnover ?? null, passes: !fails.length && sharpe != null, unreliable, fails, repair, rank: null, meetsTarget: !unreliable && passesSigned && (s ?? 0) >= spec.targetSharpe && (f ?? 0) >= spec.targetFitness, reversed, signedExpression };
      });
      const abs = (r: TrialJudged, v: number | null) => (v == null ? 0 : r.reversed ? -v : v);
      const ranked = rows.filter((r) => r.fitness != null && r.sharpe != null && !r.unreliable).sort((a, b) => abs(b, b.fitness) - abs(a, a.fitness) || abs(b, b.sharpe) - abs(a, a.sharpe));
      ranked.forEach((r, i) => (r.rank = i + 1));
      return rows.sort((a, b) => (a.rank ?? 1e9) - (b.rank ?? 1e9));
    },
    async operatorStanding() {
      gate();
      const audit = (o: (typeof OPS)[number], used: boolean): AuditedOperator => ({ name: o.name, category: o.category, regular: used ? 1 + Math.floor(hash(o.name) * 6) : 0, selection: o.name === 'rank' ? 2 : 0, combo: 0, scopes: o.name === 'rank' ? ['REGULAR', 'COMBO', 'SELECTION'] : ['REGULAR'] });
      return {
        best: ['ts_rank', 'group_rank', 'ts_zscore', 'rank', 'ts_decay_linear', 'ts_av_diff', 'zscore'].map((name, i) => ({ name, category: OPS.find((o) => o.name === name)?.category ?? null, alphas: 46 - i * 4, submitted: 6 - Math.min(5, i), sharpe: 1.9 - i * 0.12, fitness: 1.45 - i * 0.1, ranked: 46 - i * 4 >= 20 })),
        primary: [{ name: 'rank', count: 31 }, { name: 'group_neutralize', count: 12 }, { name: 'ts_decay_linear', count: 7 }],
        secondary: [{ name: 'ts_mean', count: 18 }, { name: 'ts_delta', count: 15 }, { name: 'ts_zscore', count: 6 }],
        runnable: OPS.length,
        audit: { quarter: '2026Q4', since: '2026-10-01', alphas: 6, used: OPS.filter((o) => usedThisQuarter.has(o.name)).map((o) => audit(o, true)), unused: OPS.filter((o) => !usedThisQuarter.has(o.name)).map((o) => audit(o, false)) },
      };
    },
    async yourRecord(req) {
      gate();
      const mine = alphas().filter((a) => (a.kind ?? 'REGULAR') === 'REGULAR' && (!req.submittedOnly || a.dateSubmitted) && (!req.region || a.region === req.region));
      const by = new Map<string, AlphaRow[]>();
      for (const a of mine) {
        const k = `${a.region} D${a.delay} ${a.universe}`;
        by.set(k, [...(by.get(k) ?? []), a]);
      }
      const markets: MarketRecord[] = [...by].map(([market, rows]) => {
        const n = rows.length;
        const prior = rows.reduce((s, r) => s + Math.min(5, r.is?.fitness ?? 0), 0) / n;
        const os = true;
        return {
          market, instrumentType: 'EQUITY', region: rows[0].region ?? 'USA', delay: rows[0].delay ?? 1, universe: rows[0].universe ?? 'TOP3000', alphas: n, withOs: Math.floor(n / 2), prior,
          neutralization: [stat('INDUSTRY', n, prior, os), stat('SUBINDUSTRY', Math.max(1, n - 2), prior, os)],
          decay: [stat('1–3', n, prior, os), stat('0', 2, prior, os)],
          truncation: [stat('0.06–0.10', n, prior, os)],
          datasets: [stat('pv1', n, prior, os), stat('fundamental6', 3, prior, os), stat('analyst4', 2, prior, false)],
          categories: [stat('pv', n, prior, os), stat('fundamental', 3, prior, os)],
          outerOperators: [stat('rank', Math.ceil(n / 2), prior, os), stat('group_neutralize', 2, prior, os)],
          crowding: [stat('1–5', 2, prior + 0.4, os), stat('6–50', 3, prior + 0.1, os), stat('over 500', n, prior - 0.2, os)],
          coverage: [stat('90% or more', n, prior + 0.2, os), stat('50–70%', 2, prior - 0.3, os)],
          fieldCount: [stat('2 fields', 2, prior + 0.25, os), stat('1 field', n, prior, os)],
          fieldType: [stat('matrix only', n, prior, os)],
        };
      });
      return { markets, alphas: mine.length, leftOut: 0, notes: markets.length ? [] : ['no submitted regular alphas with settings and figures yet: fetch your alphas on the Data screen, or include unsubmitted ones'] };
    },
    async harvest(minSharpe, minFitness, limit) {
      gate();
      const items: HarvestItem[] = [
        { alphaId: 'HARV-9f2a', expression: 'rank(fnd28_capex_to_assets)', region: 'USA', universe: 'TOP3000', delay: 1, neutralization: 'SUBINDUSTRY', sharpe: 1.94, fitness: 1.31, turnover: 0.18, returns: 0.11, pitwall: false, shape: 'atom', fields: ['fnd28_capex_to_assets'], datasets: ['fundamental28'], categories: ['fundamental'], action: { kind: 'fillPyramid', category: 'fundamental', have: 1, target: 3 }, pyramidHave: 1, pyramidTarget: 3, selfCorrelation: null },
        { alphaId: 'HARV-3c71', expression: '-ts_rank(anl14_rev_q1_ratio, 22)', region: 'USA', universe: 'TOP3000', delay: 1, neutralization: 'SECTOR', sharpe: 1.73, fitness: 1.08, turnover: 0.31, returns: 0.09, pitwall: true, shape: 'singleField', fields: ['anl14_rev_q1_ratio'], datasets: ['analyst14'], categories: ['analyst'], action: { kind: 'engineer', reason: 'a single-field idea in a filled pyramid: engineer it onto other fields and datasets' }, pyramidHave: 3, pyramidTarget: 3, selfCorrelation: null },
        { alphaId: 'HARV-aa05', expression: 'ts_zscore(divide(opt9_skew_30d, close), 66)', region: 'USA', universe: 'TOP3000', delay: 1, neutralization: 'MARKET', sharpe: 1.61, fitness: 1.02, turnover: 0.44, returns: 0.08, pitwall: false, shape: 'multi', fields: ['opt9_skew_30d', 'close'], datasets: ['option9', 'pv1'], categories: ['option', 'pv'], action: { kind: 'submit' }, pyramidHave: 4, pyramidTarget: 3, selfCorrelation: null },
      ];
      return items.filter((i) => (i.sharpe ?? 0) >= minSharpe && (i.fitness ?? 0) >= minFitness).slice(0, limit);
    },
    async harvestCorrelation(alphaId, minSharpe, minFitness) {
      gate();
      const base = (await this.harvest(minSharpe, minFitness, 500)).find((i) => i.alphaId === alphaId);
      if (!base) throw { kind: 'notFound', message: 'that alpha is no longer in the harvest' };
      const corr = alphaId === 'HARV-3c71' ? 0.82 : 0.28;
      const action: HarvestAction = corr > 0.7 ? { kind: 'decorrelate', reason: `correlates ${corr.toFixed(2)} with your book (over 0.70)` } : base.action;
      return { ...base, selfCorrelation: corr, action };
    },
    async untappedFields(req) {
      gate();
      const pool: Omit<FoundField, 'expected' | 'why' | 'regions'>[] = [
        { id: 'anl14_rev_q1_ratio', kind: 'MATRIX', datasetId: 'analyst14', category: 'analyst', description: 'Net revisions over estimates, next quarter', coverage: 0.93, history: 0.96, users: 0, alphas: 0 },
        { id: 'oth41_supply_chain_cnt', kind: 'MATRIX', datasetId: 'other41', category: 'other', description: 'Customers named in filings', coverage: 0.88, history: 0.91, users: 2, alphas: 3 },
        { id: 'fnd28_capex_to_assets', kind: 'MATRIX', datasetId: 'fundamental28', category: 'fundamental', description: 'Capital expenditure over total assets', coverage: 0.95, history: 0.97, users: 4, alphas: 11 },
        { id: 'mdl77_default_prob', kind: 'MATRIX', datasetId: 'model77', category: 'model', description: 'One-year default probability', coverage: 0.9, history: 0.86, users: 1, alphas: 2 },
        { id: 'nws30_event_tone', kind: 'VECTOR', datasetId: 'news30', category: 'news', description: 'Tone of event headlines', coverage: 0.76, history: 0.84, users: 0, alphas: 0 },
        { id: 'opt9_skew_30d', kind: 'MATRIX', datasetId: 'option9', category: 'option', description: '30-day implied volatility skew', coverage: 0.81, history: 0.9, users: 7, alphas: 22 },
        { id: 'fnd28_update_flag', kind: 'MATRIX', datasetId: 'fundamental28', category: 'fundamental', description: 'Update flag for the record', coverage: 0.99, history: 0.99, users: 0, alphas: 0 },
      ];
      const leftOut: Record<string, number> = { 'too many researchers use it, or unknown': 1840, 'coverage under the floor': 612, 'history under the floor': 233 };
      const fields: FoundField[] = [];
      for (const f of pool) {
        if (/update_flag/.test(f.id)) {
          leftOut['an id, a sequence number or an update flag'] = (leftOut['an id, a sequence number or an update flag'] ?? 0) + 1;
          continue;
        }
        if (req.virginOnly && f.alphas !== 0) continue;
        if (req.maxUsers != null && (f.users ?? 99) > req.maxUsers) continue;
        if ((f.coverage ?? 0) < req.minCoverage || (f.history ?? 0) < req.minHistory) continue;
        if (!req.kinds.includes(f.kind)) continue;
        const record = f.category === 'fundamental' ? 1.31 : f.category === 'analyst' ? 1.22 : 1.05;
        const crowd = 0.6 / (1 + (f.users ?? 0) / 5);
        const expected = record + crowd + 0.5 * Math.max(0, (f.coverage ?? 0) - req.minCoverage) + 0.3 * Math.max(0, (f.history ?? 0) - req.minHistory) + (f.kind === 'MATRIX' ? 0.1 : 0);
        fields.push({ ...f, expected, why: [`your record with ${f.category} here: ${record.toFixed(2)} over ${f.category === 'fundamental' ? 3 : 2} alpha(s)`, f.users === 0 ? 'nobody uses it yet' : `${f.users} researcher(s) use it`, `coverage ${Math.round((f.coverage ?? 0) * 100)}%`, `history ${Math.round((f.history ?? 0) * 100)}%`], regions: f.datasetId === 'analyst14' ? ['EUR', 'ASI'] : f.datasetId === 'fundamental28' ? ['EUR'] : [] });
      }
      fields.sort((a, b) => b.expected - a.expected);
      return { scope: `${req.instrumentType} ${req.region} D${req.delay} ${req.universe}`, fields: fields.slice(0, req.count), considered: 2731, eligible: fields.length, leftOut, recordAlphas: 6, notes: [] };
    },
    async powerPool(marks) {
      gate();
      const mine = alphas().filter((a) => (a.kind ?? 'REGULAR') === 'REGULAR' && (!marks.region || a.region === marks.region) && a.status !== 'DECOMMISSIONED' && (marks.includeSubmitted || !a.dateSubmitted));
      const all: PowerPoolCandidate[] = mine.map((a, i) => {
        const t = 0.06 + (i % 9) / 40;
        const r = 0.07 + (i % 6) / 50;
        return { alphaId: a.alphaId, name: a.name, code: a.code, universe: a.universe, sharpe: a.is?.sharpe ?? null, fitness: a.is?.fitness ?? null, turnover: t, returns: r, drawdown: 0.02 + (i % 5) / 100, prodCorrelation: 0.3 + (i % 4) / 10, submitted: !!a.dateSubmitted, fails: null, maxCorrelation: null, picked: false };
      });
      const pct = (x: number) => `${(x * 100).toFixed(1)}%`;
      for (const c of all) {
        const t = c.turnover ?? 0, r = c.returns ?? 0, d = c.drawdown ?? 0;
        c.fails = t > marks.maxTurnover ? `turnover ${pct(t)} over ${pct(marks.maxTurnover)}` : r < marks.minReturns ? `returns ${pct(r)} under ${pct(marks.minReturns)}` : d > marks.maxDrawdown ? `drawdown ${pct(d)} over ${pct(marks.maxDrawdown)}` : (c.sharpe ?? 0) < marks.minSharpe ? `Sharpe ${(c.sharpe ?? 0).toFixed(2)} under ${marks.minSharpe}` : (c.fitness ?? 0) < marks.minFitness ? `fitness ${(c.fitness ?? 0).toFixed(2)} under ${marks.minFitness}` : t > r * marks.turnoverToReturnsHigh ? `turnover ${pct(t)} far above returns ${pct(r)}` : t < r * marks.turnoverToReturnsLow ? `turnover ${pct(t)} far below returns ${pct(r)}` : (c.prodCorrelation ?? 0) > marks.maxProdCorrelation ? `production correlation ${(c.prodCorrelation ?? 0).toFixed(2)} over ${marks.maxProdCorrelation}` : null;
      }
      const good = all.filter((c) => !c.fails).sort((a, b) => (b.sharpe ?? 0) - (a.sharpe ?? 0));
      const picked: PowerPoolCandidate[] = [];
      const correlated: PowerPoolCandidate[] = [];
      for (const c of good) {
        c.maxCorrelation = picked.length ? 0.1 + hash(c.alphaId) * 0.4 : null;
        if (picked.length < marks.count && (c.maxCorrelation ?? 0) <= marks.maxPairwise) picked.push({ ...c, picked: true });
        else correlated.push(c);
      }
      return { picked, correlated, missed: all.filter((c) => c.fails), notes: [] };
    },
    async powerPoolReview(marks) {
      gate();
      // Preview: treat a stable third of the region's regular alphas as PowerPoolSelected-tagged.
      const mine = alphas().filter((a) => (a.kind ?? 'REGULAR') === 'REGULAR' && (!marks.region || a.region === marks.region) && (a.tags ?? []).includes('PowerPoolSelected'));
      const tagged = mine.length ? mine : alphas().filter((a) => (a.kind ?? 'REGULAR') === 'REGULAR' && (!marks.region || a.region === marks.region)).filter((_, i) => i % 3 === 0);
      const pct = (x: number) => `${(x * 100).toFixed(1)}%`;
      const sorted = [...tagged].sort((a, b) => (b.is?.sharpe ?? 0) - (a.is?.sharpe ?? 0));
      let keep = 0, remove = 0, kept = 0;
      const rows: PowerPoolTagged[] = sorted.map((a, i) => {
        const t = 0.06 + (i % 9) / 40, r = 0.07 + (i % 6) / 50, d = 0.02 + (i % 5) / 100;
        const decommissioned = a.status === 'DECOMMISSIONED';
        const miss = t > marks.maxTurnover ? `turnover ${pct(t)} over ${pct(marks.maxTurnover)}` : r < marks.minReturns ? `returns ${pct(r)} under ${pct(marks.minReturns)}` : (a.is?.sharpe ?? 0) < marks.minSharpe ? `Sharpe under ${marks.minSharpe}` : null;
        const inner = kept > 0 ? 0.1 + hash(a.alphaId) * 0.45 : null;
        let recommend: 'keep' | 'remove' = 'keep';
        let reason = 'clears the marks and adds something distinct';
        if (decommissioned) { recommend = 'remove'; reason = 'decommissioned: it is not live'; }
        else if (miss) { recommend = 'remove'; reason = `misses the marks: ${miss}`; }
        else if ((inner ?? 0) > marks.maxPairwise) { recommend = 'remove'; reason = `daily PnL correlates ${(inner ?? 0).toFixed(2)} with a stronger tagged alpha (over ${marks.maxPairwise.toFixed(2)})`; }
        if (recommend === 'keep') { keep++; kept++; } else remove++;
        return { alphaId: a.alphaId, name: a.name, code: a.code, universe: a.universe, sharpe: a.is?.sharpe ?? null, fitness: a.is?.fitness ?? null, turnover: t, returns: r, drawdown: d, prodCorrelation: 0.3 + (i % 4) / 10, submitted: !!a.dateSubmitted, innerCorrelation: inner, recommend, reason };
      });
      const shortBy = Math.max(0, 25 - keep);
      const notes: string[] = [];
      if (shortBy > 0) notes.push(`${keep} of 25 kept${marks.region ? ` in ${marks.region}` : ''}: tag ${shortBy} more good, distinct alpha(s) (use the picker below to find them)`);
      if (remove > 0) notes.push(`${remove} tagged alpha(s) are recommended for untagging on BRAIN (they miss the marks, are decommissioned, or duplicate a stronger one)`);
      if (!rows.length) notes.push('no alpha here carries the PowerPoolSelected tag: tag your Power Pool alphas on BRAIN, then fetch them again');
      const keptRows = rows.filter((x) => x.recommend === 'keep' && x.innerCorrelation != null);
      const meanInnerCorrelation = keptRows.length ? keptRows.reduce((s, x) => s + (x.innerCorrelation ?? 0), 0) / keptRows.length : null;
      return { region: marks.region, alphas: rows, keep, remove, target: 25, shortBy, meanInnerCorrelation, notes };
    },
    async osmosisFrontier(scope) {
      gate();
      const ids = alphas().filter((a) => a.status === 'ACTIVE' && a.region === (scope.region || 'USA')).map((a) => a.alphaId).slice(0, 6);
      if (ids.length < 2) return null;
      const n = ids.length;
      const mu = ids.map((id) => 0.08 + hash(id) * 0.1);
      const vol = ids.map((id) => 0.05 + hash(`${id}v`) * 0.06);
      const frontier = Array.from({ length: 14 }, (_, k) => {
        const x = k / 13;
        const v = 0.025 + x * 0.05;
        const ret = 0.07 + 0.12 * Math.sqrt(x);
        return { weights: ids.map(() => 1 / n), ret, vol: v, sharpe: ret / v };
      });
      const tangency = frontier.reduce((a, b) => (b.sharpe > a.sharpe ? b : a));
      const result: Frontier = {
        ids, days: 504, frontier, tangency,
        equalWeight: { weights: ids.map(() => 1 / n), ret: mu.reduce((s, m) => s + m, 0) / n, vol: 0.045, sharpe: mu.reduce((s, m) => s + m, 0) / n / 0.045 },
        singles: ids.map((_, i) => ({ weights: ids.map((__, j) => (i === j ? 1 : 0)), ret: mu[i], vol: vol[i], sharpe: mu[i] / vol[i] })),
        bestN: ids.map((id, i) => ({ n: i + 1, added: id, sharpe: 1.6 + 0.5 * Math.log(i + 1) - (i > 3 ? 0.2 * (i - 3) : 0) })),
      };
      return result;
    },
    async geniusHistory(limit) {
      gate();
      return Array.from({ length: Math.min(limit, 6) }, (_, i): GeniusSnapshot => {
        const day = new Date(Date.UTC(2026, 10, 12) - i * 86_400_000).toISOString().slice(0, 10);
        const signals = 9 - i;
        const change: Record<string, number> = i < 5 ? { signals: 1, totalOperators: 1, streak: 1 } : {};
        return { day, stats: { quarter: '2026Q4', signals, pyramids: 6 - Math.floor(i / 2), avgOperators: 4.1 + i * 0.05, avgFields: 1.6, totalOperators: 21 - i, totalFields: 13 - Math.floor(i / 2), streak: 12 - i, geniusLevel: 'Expert' }, change };
      });
    },
  };
}
