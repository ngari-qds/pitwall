// Browser preview of SPC prompts: kept in memory, "generated" and "run" without an AI provider (the
// desktop app asks your AI Engineer), and checked the way the app checks them.
import type { Api, SpcChecked, SpcInstrument, SpcOverview, SpcPosition, SpcPrompt, SpcView } from './types';

type SpcApi = Pick<Api, 'spcOverview' | 'spcGenerate' | 'spcDesign' | 'spcSetSector' | 'spcRemoteCoverage' | 'spcSave' | 'spcRun' | 'spcCheck' | 'spcMark' | 'spcDelete' | 'spcVerify' | 'spcDropUnlisted' | 'spcSetOpenfigiKey'>;

const REGIONS = ['Americas', 'EMEA', 'APAC'];
const SECTORS = ['Information Technology', 'Health Care', 'Financials', 'Consumer Discretionary', 'Communication Services', 'Industrials', 'Consumer Staples', 'Energy', 'Materials', 'Utilities', 'Real Estate'];
const FREQUENCIES = ['Daily', 'Weekly', 'Monthly', 'Quarterly'];
const MODELS = ['Claude', 'GPT', 'Gemini', 'DeepSeek', 'Kimi', 'Qwen3', 'GLM', 'Llama', 'Minimax', 'Mistral'];

/** ISO 6166: two letters, nine letters or digits, and a Luhn check digit over the letters as 10..35. */
export function isinOk(isin: string): boolean {
  if (!/^[A-Z]{2}[A-Z0-9]{9}[0-9]$/.test(isin)) return false;
  const digits = isin
    .slice(0, 11)
    .split('')
    .map((c) => (/[0-9]/.test(c) ? c : String(c.charCodeAt(0) - 55)))
    .join('');
  let sum = 0;
  digits
    .split('')
    .reverse()
    .forEach((d, i) => {
      let n = Number(d);
      if (i % 2 === 0) {
        n *= 2;
        n = Math.floor(n / 10) + (n % 10);
      }
      sum += n;
    });
  return (10 - (sum % 10)) % 10 === Number(isin[11]);
}

const POOL: Record<string, [string, string, string, string, string][]> = {
  Americas: [
    ['Apple Inc.', 'AAPL', 'US0378331005', 'XNAS', 'Information Technology'],
    ['Microsoft Corporation', 'MSFT', 'US5949181045', 'XNAS', 'Information Technology'],
    ['NVIDIA Corporation', 'NVDA', 'US67066G1040', 'XNAS', 'Information Technology'],
    ['Tesla Inc.', 'TSLA', 'US88160R1014', 'XNAS', 'Consumer Discretionary'],
    ['Intel Corporation', 'INTC', 'US4581401001', 'XNAS', 'Information Technology'],
  ],
  EMEA: [
    ['SAP SE', 'SAP', 'DE0007164600', 'XETR', 'Information Technology'],
    ['BAE Systems plc', 'BA.', 'GB0002634946', 'XLON', 'Industrials'],
  ],
  APAC: [['Toyota Motor Corporation', '7203', 'JP3633400001', 'XTKS', 'Consumer Discretionary']],
};

function check(text: string): SpcChecked {
  const problems: string[] = [];
  const warnings: string[] = [];
  let items: unknown;
  try {
    const t = text.trim().replace(/^```(json)?/, '').replace(/```$/, '');
    items = JSON.parse(t);
    if (items && !Array.isArray(items) && typeof items === 'object') items = Object.values(items as object).find(Array.isArray);
  } catch {
    items = null;
  }
  if (!Array.isArray(items)) return { positions: [], json: '', problems: ['the answer is not a JSON array of positions'], warnings, regions: {}, sectors: {} };
  if (!items.length) problems.push('the model returned zero positions. Check source access and loosen candidate filters before rerunning.');
  const positions: SpcPosition[] = [];
  const sectors: Record<string, string> = {};
  items.forEach((raw, n) => {
    const p = (raw && typeof raw === 'object' ? raw : {}) as Partial<SpcPosition>;
    const at = `position ${n + 1}${p.company_name ? ` (${p.company_name})` : ''}`;
    const before = problems.length;
    if (!p.company_name) problems.push(`${at}: \`company_name\` is missing`);
    if (!p.ticker) problems.push(`${at}: \`ticker\` is missing`);
    if (!isinOk(String(p.isin ?? '').toUpperCase())) problems.push(`${at}: ISIN \`${p.isin}\` is not structurally correct (12 characters, its check digit matching)`);
    if (!/^[A-Z0-9]{4}$/.test(String(p.mic ?? '').toUpperCase())) problems.push(`${at}: MIC \`${p.mic}\` is not four letters or digits`);
    if (typeof p.confidence_score !== 'number' || p.confidence_score < -1 || p.confidence_score > 1) problems.push(`${at}: confidence_score must be from -1 to 1`);
    if (!Number.isInteger(p.investment_horizon) || (p.investment_horizon ?? 0) < 1) problems.push(`${at}: investment_horizon must be a whole number of trading days`);
    if (typeof p.return_prediction !== 'number' || p.return_prediction <= 0) problems.push(`${at}: return_prediction must be positive (the direction is the confidence's sign)`);
    if (problems.length === before) {
      const s = (raw as { gics_sector?: string }).gics_sector;
      const known = SECTORS.find((x) => x.toLowerCase() === String(s ?? '').toLowerCase());
      if (known) sectors[String(p.isin)] = known;
      const { company_name, ticker, isin, mic, confidence_score, investment_horizon, return_prediction } = p as SpcPosition;
      positions.push({ company_name, ticker, isin, mic, confidence_score, investment_horizon, return_prediction });
    }
  });
  const fields = ['company_name', 'ticker', 'isin', 'mic', 'confidence_score', 'investment_horizon', 'return_prediction'];
  if (!problems.length && (!text.trim().startsWith('[') || !text.trim().endsWith(']') || items.some((row) => Object.keys(row).length !== fields.length || fields.some((k) => !(k in row))))) {
    problems.push('BRAIN requires an exact JSON array with seven fields per row and JSON numbers');
  }
  if (positions.length && positions.every((p) => p.confidence_score === 0)) problems.push('every confidence score is zero, so the output produces no positions');
  if (positions.length && new Set(positions.map((p) => p.investment_horizon)).size === 1 && positions.length > 3) warnings.push('every position has the same horizon: tie each to its own event');
  if (positions.length && (positions.length < 30 || positions.length > 70)) warnings.push(`${positions.length} positions; about 50 is recommended`);
  const regions: Record<string, number> = {};
  for (const p of positions) {
    const r = Object.entries(POOL).find(([, rows]) => rows.some((x) => x[2] === p.isin))?.[0] ?? (p.isin.startsWith('US') ? 'Americas' : 'EMEA');
    regions[r] = (regions[r] ?? 0) + 1;
  }
  return { positions, json: problems.length ? JSON.stringify(positions, null, 2) : text.trim(), problems, warnings, regions, sectors };
}

export function previewSpc(gate: () => void): SpcApi {
  const prompts = new Map<string, SpcPrompt>();
  const designs = new Map<string, SpcView['design']>();
  // Per prompt: each instrument's sector and listing check.
  const extra = new Map<string, Map<string, { sector: string | null; listing: string | null; listingDetail: string | null }>>();
  let openfigiKey = false;
  let n = 0;
  const allInstruments = () => [...prompts.values()].flatMap((p) => (p.outputJson && p.weight > 0 && !p.problems.length ? check(p.outputJson).positions.map((x) => [p.id, x.isin] as const) : []));
  const view = (p: SpcPrompt): SpcView => {
    const c = p.outputJson ? check(p.outputJson) : null;
    const others = new Set(allInstruments().filter(([id]) => id !== p.id).map(([, i]) => i));
    const mine = c?.positions ?? [];
    const overlap = mine.length ? mine.filter((x) => others.has(x.isin)).length / mine.length : 0;
    const info = extra.get(p.id) ?? new Map();
    const instruments: SpcInstrument[] = c && !c.problems.length ? mine.map((x) => ({ isin: x.isin, ticker: x.ticker, mic: x.mic, company: x.company_name, confidence: x.confidence_score, horizon: x.investment_horizon, ret: x.return_prediction, sector: info.get(x.isin)?.sector ?? c.sectors[x.isin] ?? null, listing: info.get(x.isin)?.listing ?? null, listingDetail: info.get(x.isin)?.listingDetail ?? null })) : [];
    const bySector = new Map<string, number>();
    for (const i of instruments) if (i.sector) bySector.set(i.sector, (bySector.get(i.sector) ?? 0) + 1);
    const sectorSegs = [...bySector.entries()].filter(([, k]) => k * 10 >= instruments.length).map(([s]) => s);
    const segments = [...Object.entries(c?.regions ?? {}).filter(([, k]) => instruments.length && k * 10 >= instruments.length).map(([r]) => r), ...sectorSegs];
    const h = mine.map((x) => x.investment_horizon).sort((a, b) => a - b)[Math.floor(mine.length / 2)] ?? 0;
    return {
      prompt: p,
      check: c,
      overlap,
      suggestedWeight: c ? (c.problems.length ? 0 : Math.round((0.6 - 0.4 * overlap + (c.warnings.length ? 0 : 0.1)) * 100) / 100) : null,
      suggestedFrequency: mine.length ? (h <= 5 ? 'Daily' : h <= 25 ? 'Weekly' : h <= 70 ? 'Monthly' : 'Quarterly') : null,
      segments,
      chars: p.promptText.length,
      statesFormat: ['confidence_score', 'investment_horizon', 'return_prediction', 'isin', 'mic'].every((k) => p.promptText.includes(k)),
      instruments,
      lastRun: null,
      design: designs.get(p.id) ?? null,
    };
  };
  const get = (id: string) => {
    const p = prompts.get(id);
    if (!p) throw { kind: 'store', message: `no SPC prompt ${id}` };
    return p;
  };
  return {
    async spcRemoteCoverage() {
      gate();
      return { reviewed: 0, activeSubmissions: 0, usableSamples: 0, legacySamples: 0, legacyActive: 0, missingSamples: 0, unrecognizedSamples: 0, uniqueInstruments: 0, unclassifiedInstruments: 0, segments: {} };
    },
    async spcOverview(): Promise<SpcOverview> {
      gate();
      const views = [...prompts.values()].sort((a, b) => b.createdAt - a.createdAt).map(view);
      const isins = new Map<string, number>();
      for (const [, i] of allInstruments()) isins.set(i, (isins.get(i) ?? 0) + 1);
      const segs = new Map<string, number>();
      for (const v of views) if (v.prompt.weight > 0) for (const s of v.segments) segs.set(s, (segs.get(s) ?? 0) + 1);
      const short = [];
      if (isins.size < 500) short.push(`${isins.size} of 500 different instruments`);
      if (segs.size < 5) short.push(`${segs.size} of the 5 segments needed (of 14)`);
      const top = [...isins.entries()].sort((a, b) => b[1] - a[1])[0] ?? null;
      return {
        prompts: views,
        coverage: { prompts: views.length, active: views.filter((v) => v.prompt.weight > 0).length, tested: views.filter((v) => v.prompt.status === 'tested').length, submitted: views.filter((v) => v.prompt.status === 'submitted').length, instruments: isins.size, segments: [...segs.entries()], mostShared: top, overLimit: [], today: views.length, short },
        // The desktop app asks your AI Engineer; the preview writes and runs samples.
        crew: 'Engineer · preview samples',
        regions: REGIONS,
        sectors: SECTORS,
        frequencies: FREQUENCIES,
        models: MODELS,
        canSearch: true,
        executionModels: [{ provider: 'preview', model: 'preview-model', canSearch: true, isDefault: true }],
        openfigiKey,
      };
    },
    async spcDesign(thesis, region, sector) {
      const chosen = region ?? 'Americas';
      const index = chosen === 'EMEA' ? 'STOXX Europe 600' : chosen === 'APAC' ? 'Nikkei 225' : 'S&P 500';
      const hypothesis = thesis.trim() || 'Improving credit quality can lower refinancing risk before common equity reprices.';
      const { prompt } = await this.spcSave({
        name: `Evidence screen · ${chosen}`, thesis: hypothesis, region: chosen, sector, frequency: 'Weekly', weight: 0.5,
        promptText: `Research hypothesis: ${hypothesis}\n\nUniverse: ${index} primary ordinary equities${sector ? `, starting with ${sector}` : ''}. Exclude funds, ADRs, preferred shares and duplicate issuers.\n\nResearch: Enable live web search and thinking mode when available. Open dated issuer and listing evidence. Review up to 24 names from the last 120 days, widening to 240 days and additional sectors when coverage is thin. Confirm every ISIN, ticker and MIC.\n\nSelection: Start with 3–8 verified names and expand to 10–16 if supported. Return survivors, or [] when none qualify. Use a verified catalyst or 20 trading days and an evidence-backed positive decimal expected return.\n\nReturn only one complete JSON array with company_name, ticker, isin, mic, confidence_score (signed, nonzero), investment_horizon (positive integer trading days) and return_prediction (positive decimal), with no extra keys or commentary.`,
      });
      designs.set(prompt.id, { feasibility: `${index} constituents are the starting pool. A public signal and confirmed listing are required.`, constraints: [{ name: 'Output size', classification: 'cardinality', target: [12, 20], cap: 24 }] });
      return view(prompt);
    },
    async spcSetSector(id, isin, sector) {
      gate();
      const p = get(id);
      const info = extra.get(id) ?? new Map();
      const before = info.get(isin);
      info.set(isin, { sector, listing: before?.listing ?? null, listingDetail: before?.listingDetail ?? null });
      extra.set(id, info);
      return view(p);
    },
    async spcGenerate(guidance, region, sector) {
      gate();
      n += 1;
      const r = region ?? REGIONS[n % 3];
      const s = sector ?? SECTORS[n % SECTORS.length];
      const id = `SPC${String(n).padStart(4, '0')}`;
      const now = Date.now();
      const p: SpcPrompt = {
        id,
        name: `${s} ${['revision momentum', 'cash-flow quality', 'event drift'][n % 3]} (${r})`,
        thesis: `In ${r} ${s.toLowerCase()}, ${['upward earnings revisions keep running', 'rising free cash flow is under-priced', 'post-announcement drift persists'][n % 3]}.${guidance ? ` ${guidance}` : ''}`,
        promptText: `Preview draft ${n}: build a long/short portfolio of about 50 ${r} ${s} equities ranked by ${['analyst revision breadth', 'free-cash-flow yield change', 'reaction to the last announcement'][n % 3]}. Use the lowest temperature. Output only a JSON array of objects with company_name, ticker, isin (real, structurally correct), mic, confidence_score (-1 to 1), investment_horizon (trading days, tied to each company's next catalyst) and return_prediction (positive, over that horizon).`,
        region: r,
        sector: s,
        frequency: 'Weekly',
        weight: 0.5,
        source: 'ai',
        outputJson: null,
        problems: [],
        model: null,
        modelVersion: null,
        runAt: null,
        status: 'draft',
        submittedAt: null,
        createdAt: now,
        updatedAt: now,
      };
      prompts.set(id, p);
      return view(p);
    },
    async spcSave(d) {
      gate();
      if (!d.promptText.trim()) throw { kind: 'invalid', message: 'the prompt has no text' };
      if (d.promptText.length > 10_000) throw { kind: 'invalid', message: 'the competition takes at most 10,000 characters' };
      const same = [...prompts.values()].find((p) => p.id !== d.id && p.promptText.trim().toLowerCase() === d.promptText.trim().toLowerCase());
      if (same) throw { kind: 'invalid', message: `it reads like "${same.name}", which you have: change the idea, not the wording` };
      const now = Date.now();
      const before = d.id ? prompts.get(d.id) : undefined;
      const changed = before ? before.promptText !== d.promptText : true;
      if (before && changed) designs.delete(before.id);
      n += before ? 0 : 1;
      const p: SpcPrompt = {
        ...(before ?? { id: `SPC${String(n).padStart(4, '0')}`, source: 'you', outputJson: null, problems: [], model: null, modelVersion: null, runAt: null, status: 'draft', submittedAt: null, createdAt: now }),
        name: d.name.trim() || 'SPC prompt',
        thesis: d.thesis,
        promptText: d.promptText,
        region: d.region,
        sector: d.sector,
        frequency: d.frequency,
        weight: Math.round(Math.min(1, Math.max(0, d.weight)) * 100) / 100,
        updatedAt: now,
        ...(before && changed ? { outputJson: null, problems: [], model: null, modelVersion: null, runAt: null, status: before.status === 'submitted' ? 'submitted' : 'draft' } : {}),
      } as SpcPrompt;
      prompts.set(p.id, p);
      return view(p);
    },
    async spcRun(id, search) {
      gate();
      const p = get(id);
      await new Promise((r) => setTimeout(r, 400));
      const rows = POOL[p.region ?? 'Americas'] ?? POOL.Americas;
      const out = rows.map(([company_name, ticker, isin, mic], i) => ({ company_name, ticker, isin, mic, confidence_score: i % 3 === 2 ? -0.4 : 0.7 - i * 0.05, investment_horizon: 10 + i * 7, return_prediction: 0.02 + i * 0.005 }));
      const v = await this.spcCheck(id, JSON.stringify(out), 'Claude', 'preview-model');
      for (const [, , isin, , sector] of rows) await this.spcSetSector(id, isin, sector);
      return { ...view(v.prompt), lastRun: { searched: search, searches: search ? rows.length + 2 : 0 } };
    },
    async spcVerify(id) {
      gate();
      const p = get(id);
      await new Promise((r) => setTimeout(r, 300));
      const known = new Map(Object.values(POOL).flat().map((r) => [r[2], r] as const));
      const info = extra.get(id) ?? new Map();
      for (const i of view(p).instruments) {
        const row = known.get(i.isin);
        const listing = !row ? 'notFound' : row[3] === i.mic ? 'listed' : 'otherExchange';
        info.set(i.isin, { sector: i.sector, listing, listingDetail: !row ? 'OpenFIGI has no such ISIN' : row[3] === i.mic ? `${row[0].toUpperCase()} · ${row[1]}` : `not on ${i.mic}: ${row[0]} · ${row[1]} (${row[3]})` });
      }
      extra.set(id, info);
      return view(p);
    },
    async spcDropUnlisted(id) {
      gate();
      const p = get(id);
      const info = extra.get(id) ?? new Map();
      const keep = check(p.outputJson ?? '[]').positions.filter((x) => info.get(x.isin)?.listing !== 'notFound');
      p.outputJson = JSON.stringify(keep, null, 2);
      return view(p);
    },
    async spcSetOpenfigiKey(key) {
      gate();
      openfigiKey = !!key?.trim();
    },
    async spcCheck(id, output, model, modelVersion) {
      gate();
      const p = get(id);
      const c = check(output);
      extra.set(id, new Map(c.positions.map((x) => [x.isin, { sector: c.sectors[x.isin] ?? null, listing: null, listingDetail: null }])));
      Object.assign(p, { outputJson: output.trim(), problems: c.problems, model, modelVersion, runAt: Date.now(), status: p.status === 'submitted' ? 'submitted' : c.problems.length ? 'draft' : 'tested' });
      return view(p);
    },
    async spcMark(id, submitted) {
      gate();
      const p = get(id);
      p.status = submitted ? 'submitted' : p.outputJson && !p.problems.length ? 'tested' : 'draft';
      p.submittedAt = submitted ? Date.now() : null;
      return view(p);
    },
    async spcDelete(id) {
      gate();
      prompts.delete(id);
    },
  };
}
