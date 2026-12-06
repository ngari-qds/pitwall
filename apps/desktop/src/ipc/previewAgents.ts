// Browser preview data for the agents: provider presets, default charters and the crew's message
// board. The desktop app reads all of this from the Rust core.

import type { Charter, CrewMessage, MessageKind, Preset } from './types';

const p = (id: string, label: string, api: Preset['api'], base: string, jsonSchema: boolean, note: string, extra: Partial<Preset> = {}): Preset => ({
  id,
  label,
  api,
  base,
  needsKey: true,
  jsonSchema,
  local: false,
  maxTokensField: 'max_tokens',
  note,
  aggregator: false,
  ...extra,
});
const agg = (id: string, label: string, base: string, note: string, extra: Partial<Preset> = {}) => p(id, label, 'openAi', base, false, note, { aggregator: true, ...extra });

export const PRESETS: Preset[] = [
  p('anthropic', 'Claude (Anthropic)', 'anthropic', 'https://api.anthropic.com/', true, 'A key from console.anthropic.com.'),
  p('openai', 'OpenAI', 'openAi', 'https://api.openai.com/v1/', true, 'A key from platform.openai.com.', { maxTokensField: 'max_completion_tokens' }),
  p('gemini', 'Gemini (Google)', 'openAi', 'https://generativelanguage.googleapis.com/v1beta/openai/', true, "A key from Google AI Studio; uses Gemini's OpenAI-compatible endpoint."),
  p('deepseek', 'DeepSeek', 'openAi', 'https://api.deepseek.com/v1/', false, 'A key from platform.deepseek.com.'),
  p('mistral', 'Mistral', 'openAi', 'https://api.mistral.ai/v1/', true, 'A key from console.mistral.ai.'),
  p('groq', 'Groq', 'openAi', 'https://api.groq.com/openai/v1/', false, 'A key from console.groq.com.'),
  p('xai', 'Grok (xAI)', 'openAi', 'https://api.x.ai/v1/', true, 'A key from console.x.ai.'),
  agg('openrouter', 'OpenRouter', 'https://openrouter.ai/api/v1/', "One key for many vendors' models, from openrouter.ai."),
  agg('together', 'Together AI', 'https://api.together.xyz/v1/', 'Open models from many labs; a key from api.together.ai.'),
  agg('fireworks', 'Fireworks AI', 'https://api.fireworks.ai/inference/v1/', 'Open models from many labs; a key from fireworks.ai.'),
  agg('aimlapi', 'AI/ML API', 'https://api.aimlapi.com/v1/', "One key for many vendors' models, from aimlapi.com."),
  agg('requesty', 'Requesty', 'https://router.requesty.ai/v1/', "One key for many vendors' models, from requesty.ai."),
  agg('huggingface', 'Hugging Face Inference Providers', 'https://router.huggingface.co/v1/', 'Models served by many inference providers; a token from huggingface.co.'),
  agg('nvidia', 'NVIDIA NIM', 'https://integrate.api.nvidia.com/v1/', "Many labs' models hosted by NVIDIA; a key from build.nvidia.com."),
  agg('vercel', 'Vercel AI Gateway', 'https://ai-gateway.vercel.sh/v1/', "One key for many vendors' models, from vercel.com."),
  p('cerebras', 'Cerebras', 'openAi', 'https://api.cerebras.ai/v1/', false, 'A key from cloud.cerebras.ai.'),
  agg('litellm', 'LiteLLM proxy (yours)', 'http://127.0.0.1:4000/v1/', 'A LiteLLM proxy you run, routing to any providers you configured in it.', { needsKey: false }),
  p('ollama', 'Ollama (this computer)', 'ollama', 'http://127.0.0.1:11434/', true, 'Install Ollama and pull a model; nothing leaves this computer.', { needsKey: false, local: true }),
  p('lmstudio', 'LM Studio (this computer)', 'openAi', 'http://127.0.0.1:1234/v1/', true, "Start LM Studio's local server; nothing leaves this computer.", { needsKey: false, local: true }),
  p('custom', 'Other OpenAI-compatible service', 'openAi', '', false, 'Any service with an OpenAI-compatible API; enter its address.'),
];

const TOOLS: Record<string, string[]> = {
  strategist: ['coverage', 'list_datasets', 'search_fields', 'list_lessons'],
  engineer: ['search_fields', 'check_expression', 'list_lessons'],
  scrutineer: ['check_expression', 'list_lessons'],
};

/** What every role may use (a charter can only narrow it). */
export function roleTools(role: string): string[] {
  return TOOLS[role] ?? [];
}

const c = (role: string, goal: string, allowed: string[], outOfScope: string[], qualityBar: string[], handsOffTo: string[], stopWhen: string, budgetTokens: number, askBefore: string[] = []): Charter => ({
  role,
  goal,
  allowed,
  outOfScope,
  qualityBar,
  tools: roleTools(role),
  handsOffTo,
  stopWhen,
  askBefore,
  budgetTokens,
});

export function defaultCharters(): Record<string, Charter> {
  return {
    strategist: c('strategist', 'Turn your request, or a recommendation when you leave it empty, into a mission plan of one to four campaigns this account can run.', ['choose regions, delays and universes from what the account may use', "choose data categories, the structure mix, the data strategy and the generator's sources", 'split the simulation budget between campaigns'], ['simulating anything', 'cross-dataset campaigns over more than two data categories', 'alphas with more than two data fields'], ["every campaign's why cites numbers from the tools", 'prefer under-covered pyramids, less crowded data and verified lessons', 'respect what you asked for'], ['principal'], 'after one plan, and at most one revision when the Team Principal raises concerns', 80_000, ['planning more simulations than you asked for']),
    engineer: c('engineer', 'Write new candidate expressions for a campaign, each with an economic rationale.', ["use the campaign's data categories, fields and structure classes", "use operators from the account's catalog"], ['simulating or ranking candidates', 'more data fields than the campaign allows', 'repeating the archetype templates'], ['every expression compiles', 'a mechanism: who is on the other side of the trade and why the effect persists', "the Scrutineer's last critiques are addressed"], ['scrutineer'], 'after the number of drafts asked for', 60_000),
    scrutineer: c('scrutineer', 'Review every candidate before a simulation is spent on it.', ['reject candidates with no plausible mechanism, mixed units, look-ahead, duplicated substance or broken structure rules'], ['judging expected performance (the gates do that)', 'rewriting candidates'], ['one verdict per candidate, with a reason the Engineer can act on'], ['engineer'], 'after one verdict per candidate', 40_000),
    analyst: c('analyst', 'Propose at most three refinements for a candidate that passed the local gates.', ['move a window to a neighbouring canonical value', "change the neutralization within the region's list", 'change decay', 'flip the sign when the statistics show it works in reverse'], ['adding fields or operators'], ['a one-sentence diagnosis that cites the numbers'], ['engineer'], 'after at most three refinements', 30_000),
    scribe: c('scribe', 'Describe a shortlisted alpha: idea, data and operators.', ['explain what the expression does from its fields and operators'], ['claims about performance'], ['at least 100 characters together', 'every field and operator named'], [], 'after one description', 12_000),
    librarian: c('librarian', 'State at most three lessons from a finished campaign worth carrying into later ones.', ["generalise from the bandit's arms and the gate rejections"], ['lessons from fewer than eight tries'], ['each lesson names its arm and quotes its numbers'], ['strategist'], 'after at most three lessons', 20_000),
    principal: c('principal', 'Coordinate the crew: review plans against the boundaries, summarise outcomes, and decide what an autopilot does next or that it stops.', ['approve a plan or send it back once with concerns', "start the next mission within the autopilot's boundaries", 'stop the autopilot with a reason'], ['changing budgets or boundaries', 'recommending a submission'], ['decisions cite the numbers given', 'stop when the goal is met, the budget is spent, or progress has stalled'], ['strategist', 'you'], 'after one decision per step', 20_000, ["anything outside the autopilot's charter"]),
  };
}

const board: CrewMessage[] = [];
let boardSeq = 1;

export function post(thread: string, fromRole: string, toRole: string, kind: MessageKind, body: string, provider: string | null = null, model: string | null = null) {
  board.push({ id: boardSeq++, thread, fromRole, toRole, kind, body, data: null, provider, model, createdAt: Date.now() });
}

export function messages(thread: string, limit: number): CrewMessage[] {
  return board.filter((m) => m.thread === thread).slice(-limit);
}

export function threads(): { thread: string; messages: number; lastAt: number }[] {
  const by = new Map<string, { thread: string; messages: number; lastAt: number }>();
  for (const m of board) {
    const t = by.get(m.thread) ?? { thread: m.thread, messages: 0, lastAt: 0 };
    t.messages += 1;
    t.lastAt = Math.max(t.lastAt, m.createdAt);
    by.set(m.thread, t);
  }
  return [...by.values()].sort((a, b) => b.lastAt - a.lastAt);
}
