// Browser preview of an alpha's write-up: the expression split into steps, a drafted name per step,
// the HYPOTHESIS / IMPLEMENTATION comment and the description, then a made-up re-simulation that
// "matches" a few seconds later. The desktop app splits with its compiler, checks the draft against
// the alpha, re-simulates on BRAIN and writes the name and description there.

import type { AlphaRow, Api, WriteupDraft, WriteupStep, WriteupView } from './types';

type WriteupApi = Pick<Api, 'writeupView' | 'writeupWrite' | 'writeupSave' | 'writeupQueue' | 'writeupAdvance'>;

interface Split {
  steps: WriteupStep[];
  resultLine: string;
  fields: string[];
}

/** Splits nested calls into steps (innermost first); everything else is kept as written. */
export function splitExpression(expression: string): Split {
  const steps: WriteupStep[] = [];
  const fields = new Set<string>();
  const seen = new Map<string, string>();
  function walk(text: string): string {
    let out = '';
    let i = 0;
    while (i < text.length) {
      const m = /^[A-Za-z_][A-Za-z0-9_]*/.exec(text.slice(i));
      if (!m) {
        out += text[i];
        i += 1;
        continue;
      }
      const name = m[0];
      let j = i + name.length;
      while (text[j] === ' ') j += 1;
      if (text[j] !== '(') {
        if (!/^step\d+$/.test(name) && !text.slice(j).startsWith('=')) fields.add(name);
        out += name;
        i += name.length;
        continue;
      }
      let depth = 0;
      let k = j;
      for (; k < text.length; k += 1) {
        if (text[k] === '(') depth += 1;
        else if (text[k] === ')') {
          depth -= 1;
          if (depth === 0) break;
        }
      }
      const inner = text.slice(j + 1, k);
      const args: string[] = [];
      let d = 0;
      let start = 0;
      for (let p = 0; p < inner.length; p += 1) {
        if (inner[p] === '(') d += 1;
        else if (inner[p] === ')') d -= 1;
        else if (inner[p] === ',' && d === 0) {
          args.push(inner.slice(start, p));
          start = p + 1;
        }
      }
      args.push(inner.slice(start));
      const code = `${name}(${args.map((a) => walk(a.trim())).join(', ')})`;
      let key = seen.get(code);
      if (!key) {
        key = `step${steps.length + 1}`;
        seen.set(code, key);
        steps.push({ key, label: key, operator: name, code, full: text.slice(i, k + 1) });
      }
      out += key;
      i = k + 1;
    }
    return out;
  }
  const resultLine = walk(expression.trim());
  return { steps, resultLine, fields: [...fields] };
}

const EMPTY: WriteupDraft = { names: {}, title: '', hypothesis: '', implementation: '', idea: '', dataRationale: '', operatorRationale: '' };

function snake(s: string): string {
  return s.replace(/^(ts|vec|group)_/, '').replace(/[^a-z0-9_]/g, '_');
}

function draftFor(split: Split): WriteupDraft {
  const ops = split.steps.map((s) => s.operator);
  const field = split.fields[0] ?? 'the data';
  const names: Record<string, string> = {};
  split.steps.forEach((s, i) => {
    names[s.key] = `${field.split('_').slice(-1)[0]}_${snake(s.operator)}${i ? '' : '_raw'}`.toLowerCase();
  });
  const negated = split.resultLine.trim().startsWith('-');
  return {
    names,
    title: `${field.replace(/[^A-Za-z0-9]/g, ' ').split(' ').filter(Boolean).slice(-2).map((w) => w[0].toUpperCase() + w.slice(1)).join('')}Signal`,
    hypothesis: `Stocks with unusual readings in ${field} tend to ${negated ? 'underperform' : 'outperform'} their peers.`,
    implementation: `${ops.join(', then ')} transform ${field} step by step${negated ? ', and the sign is flipped' : ''}.`,
    idea: `An extreme ${field} reading signals information the market has not priced yet, which predicts ${negated ? 'weaker' : 'stronger'} forward returns.`,
    dataRationale: `I use ${split.fields.join(' and ') || field} because it records the behaviour the idea is about, for every stock each day.`,
    operatorRationale: `I use ${ops.join(', ')} to turn the raw data into one comparable value per stock${negated ? '; the negative sign shorts the names with the highest readings' : ''}.`,
  };
}

export function previewWriteup(gate: () => void, alphas: () => AlphaRow[]): WriteupApi {
  const drafts = new Map<string, { state: WriteupView['state']; draft: WriteupDraft; fromAi: boolean; at: number }>();
  function expression(alphaId: string): string {
    const a = alphas().find((x) => x.alphaId === alphaId);
    if (!a?.code) throw new Error(`alpha ${alphaId} has no expression in the warehouse; fetch it first`);
    return a.code;
  }
  function view(alphaId: string): WriteupView {
    const expr = expression(alphaId);
    const split = splitExpression(expr);
    const a = alphas().find((x) => x.alphaId === alphaId);
    const prefix = `${(a?.region ?? 'USA').toUpperCase()}_D${a?.delay ?? 1}_`;
    const w = drafts.get(alphaId);
    // The re-simulation "finishes" a few seconds after it is queued.
    if (w?.state === 'queued' && Date.now() - w.at > 3000) w.state = 'ready';
    const d = w?.draft ?? EMPTY;
    const problems: string[] = [];
    if (w) {
      for (const s of split.steps) if (!d.names[s.key]?.trim()) problems.push(`${s.label} (${s.operator}) has no name`);
      if (!/^[A-Za-z][A-Za-z0-9]{2,39}$/.test(d.title.trim())) problems.push('the title must be CamelCase letters and digits, 3 to 40 characters');
      const texts: [string, string][] = [['HYPOTHESIS', d.hypothesis], ['IMPLEMENTATION', d.implementation], ['Idea', d.idea], ['Rationale for data used', d.dataRationale], ['Rationale for operators used', d.operatorRationale]];
      for (const [label, t] of texts) if (!t.trim()) problems.push(`${label} is empty`);
      for (const f of split.fields) if (!d.dataRationale.includes(f)) problems.push(`Rationale for data used does not name ${f}`);
      for (const s of split.steps) if (!d.operatorRationale.includes(s.operator)) problems.push(`Rationale for operators used does not name ${s.operator}`);
    }
    let code: string | null = null;
    if (w && split.steps.every((s) => d.names[s.key]?.trim())) {
      const rename = (t: string) => t.replace(/step\d+/g, (k) => d.names[k] ?? k);
      code = `/*\nHYPOTHESIS: ${d.hypothesis.trim()}\n\nIMPLEMENTATION: ${d.implementation.trim()}\n*/\n${split.steps.map((s) => `${d.names[s.key]} = ${rename(s.code)};`).join('\n')}\n${rename(split.resultLine)}`;
    }
    const same = w && w.state === 'ready';
    const sharpe = a?.is?.sharpe ?? 1.6;
    return {
      alphaId,
      state: w?.state ?? 'none',
      draft: d,
      fromAi: w?.fromAi ?? false,
      note: w && !w.fromAi ? 'edited by you' : null,
      steps: split.steps,
      resultLine: split.resultLine,
      expression: expr,
      problems,
      code,
      namePrefix: prefix,
      name: `${prefix}${d.title.trim()}`,
      description: `Idea: ${d.idea.trim()}\n\nRationale for data used: ${d.dataRationale.trim()}\n\nRationale for operators used: ${d.operatorRationale.trim()}`,
      trialId: w && w.state !== 'drafted' ? `T${alphaId}` : null,
      newAlphaId: same ? `${alphaId.slice(0, -1)}R` : null,
      comparison: same
        ? (['sharpe', 'fitness', 'turnover'] as const).map((m) => {
            const v = m === 'sharpe' ? sharpe : m === 'fitness' ? (a?.is?.fitness ?? 1.1) : (a?.is?.turnover ?? 0.2);
            return { metric: m, original: v, rewritten: v, same: true };
          })
        : [],
      message:
        w?.state === 'queued'
          ? 'Re-simulating the rewritten code (preview: a few seconds)'
          : w?.state === 'ready'
            ? 'Same alpha; name and description written on BRAIN. Open it and run Check submission when you are ready; nothing else is asked of BRAIN'
            : null,
    };
  }
  return {
    async writeupView(alphaId) {
      gate();
      return view(alphaId);
    },
    async writeupWrite(alphaId) {
      gate();
      await new Promise((r) => setTimeout(r, 600));
      drafts.set(alphaId, { state: 'drafted', draft: draftFor(splitExpression(expression(alphaId))), fromAi: true, at: Date.now() });
      return view(alphaId);
    },
    async writeupSave(alphaId, draft) {
      gate();
      drafts.set(alphaId, { state: 'drafted', draft, fromAi: false, at: Date.now() });
      return view(alphaId);
    },
    async writeupQueue(alphaId) {
      gate();
      const v = view(alphaId);
      if (v.state === 'none') throw new Error('write the draft first');
      if (v.problems.length) throw new Error(`fix the draft first: ${v.problems.join('; ')}`);
      const w = drafts.get(alphaId);
      if (w) {
        w.state = 'queued';
        w.at = Date.now();
      }
      return view(alphaId);
    },
    async writeupAdvance(alphaId) {
      gate();
      return view(alphaId);
    },
  };
}
