import { useEffect, useRef, useState } from 'react';
import toast from 'react-hot-toast';
import { Badge, Button, Card, Field, Input, NativeSelect, Textarea, cn } from '@pitwall/ui';
import { X } from 'lucide-react';
import { api, errorMessage, type StructureClass, type TemplateCheck, type WrittenDraft } from '../../ipc';
import { AiWrite } from '../../components/AiWrite';
import { useSimContext } from '../../lib/simContext';
import { isEnabled } from '../../lib/features';

/** Each structure: what it means, the slots it takes, and patterns to start from. */
const STRUCTURES: { value: StructureClass; label: string; hint: string; fields: string[]; starters: [string, string][] }[] = [
  {
    value: 'singleField',
    label: 'One field',
    hint: 'One data field, {f1}: its change, rank, unusualness or trend',
    fields: ['f1'],
    starters: [
      ['rank(ts_delta({f1}, {w}))', 'its change over a window'],
      ['-ts_rank({f1}, {w})', 'reversal of its recent rank'],
      ['group_rank(ts_zscore({f1}, {w}), {g})', 'unusual for it, against its peers'],
      ['rank(ts_mean({f1}, {w}) - ts_mean({f1}, {w2}))', 'a short average against a long one'],
    ],
  },
  {
    value: 'singleDataset',
    label: 'One dataset',
    hint: 'Two fields, {f1} and {f2}, from the same dataset: how they relate',
    fields: ['f1', 'f2'],
    starters: [
      ['rank({f1}) - rank({f2})', 'a spread between the two'],
      ['ts_corr(rank({f1}), rank({f2}), {w})', 'how much they move together'],
      ['rank(ts_delta({f1} / {f2}, {w}))', 'a change in their ratio (like with like)'],
      ['group_rank({f1}, {g}) * rank({f2})', 'one, weighted by the other'],
    ],
  },
  {
    value: 'crossDataset',
    label: 'Two datasets',
    hint: 'Two fields, {f1} and {f2}, from different datasets: one idea confirming another',
    fields: ['f1', 'f2'],
    starters: [
      ['rank({f1}) * rank({f2})', 'both signals agree'],
      ['if_else(rank({f2}) > 0.5, rank({f1}), -rank({f1}))', 'the first, conditioned on the second'],
      ['rank(ts_delta({f1}, {w})) - rank(ts_delta({f2}, {w}))', 'one changing faster than the other'],
      ['regression_neut(rank({f1}), rank({f2}))', 'the first, with the second taken out'],
    ],
  },
];

const SLOTS: [string, string][] = [
  ['{f1}', 'data field'],
  ['{f2}', 'second data field'],
  ['{w}', 'window'],
  ['{w2}', 'second window'],
  ['{g}', 'grouping'],
];

/**
 * A new template, written directly: choose its structure first (one field, one dataset, two
 * datasets), start from a pattern for it or write your own with slots, and save. Pitwall checks it
 * as you type: the slots fit the structure and it compiles once filled.
 */
export function NewTemplate({ onClose, onSaved }: { onClose: () => void; onSaved: (id: string) => void }) {
  const [structure, setStructure] = useState<StructureClass>('singleField');
  const [template, setTemplate] = useState('');
  const [name, setName] = useState('');
  const [why, setWhy] = useState('');
  const [horizon, setHorizon] = useState('');
  const [windows, setWindows] = useState('');
  const [check, setCheck] = useState<TemplateCheck | null>(null);
  const [busy, setBusy] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const [settings] = useSimContext('REGULAR');
  const [aiOpen, setAiOpen] = useState(false);

  /** An AI-written expression of this structure, made a template (its fields, windows and groups become slots). */
  async function fromAi(d: WrittenDraft) {
    try {
      const t = await api.templateTemplatize(d.expression);
      setTemplate(t.template);
      if (!why.trim()) setWhy(d.rationale);
      toast.success('Made a template from it: name it, then save');
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  const spec = STRUCTURES.find((s) => s.value === structure) ?? STRUCTURES[0];
  const layered: [string, string] = structure === 'singleField'
    ? ['x = ts_backfill({f1}, 63); m = ts_delta(x, {w}); r = m / (0.0001 + ts_std_dev(x, {w2})); rank(r / (1 + abs(r)))', 'backfill → drift → normalise → bound → rank']
    : ['a = rank(ts_backfill({f1}, 63)); b = rank(ts_backfill({f2}, 63)); rank(ts_delta(a - b, {w}) / {w} - ts_delta(a - b, {w2}) / {w2})', 'compare short and long relative acceleration'];
  const starters = isEnabled('advanced-alpha') ? [...spec.starters, layered] : spec.starters;
  const grid = windows
    .split(/[\s,]+/)
    .map((w) => Number(w))
    .filter((w) => Number.isInteger(w) && w > 0);
  const draft = { name, template, rationale: why, structure, horizon: horizon || null, windows: grid };

  // Checked as you type (a moment after you stop).
  useEffect(() => {
    if (!template.trim()) {
      setCheck(null);
      return;
    }
    let current = true;
    const t = setTimeout(() => {
      api
        .templateCheck(draft)
        .then((result) => { if (current) setCheck(result); })
        .catch(() => { if (current) setCheck(null); });
    }, 300);
    return () => { current = false; clearTimeout(t); };
  }, [template, name, structure]); // eslint-disable-line react-hooks/exhaustive-deps

  function insert(slot: string) {
    const el = area.current;
    if (!el) {
      setTemplate((t) => t + slot);
      return;
    }
    const at = el.selectionStart ?? template.length;
    const end = el.selectionEnd ?? at;
    setTemplate(template.slice(0, at) + slot + template.slice(end));
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(at + slot.length, at + slot.length);
    });
  }

  async function save() {
    setBusy(true);
    try {
      const saved = await api.templateSave(draft);
      toast.success(`Saved “${saved.name}”: fill it next`);
      onSaved(saved.id);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const problems = check?.problems ?? [];
  return (
    <Card className="grid gap-4 p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <span className="mb-3 block h-px w-10 bg-accent" aria-hidden="true" />
          <h3 className="font-display text-2xl font-bold uppercase leading-none text-hi">New template</h3>
          <p className="mt-1 text-xs text-md">Choose its structure, start from a pattern or write your own, then save. It joins your library, ready to fill.</p>
        </div>
        <Button size="icon" variant="ghost" onClick={onClose} aria-label="Close without saving">
          <X className="h-4 w-4" aria-hidden="true" />
        </Button>
      </div>

      <section className="grid gap-2" aria-label="Structure">
        <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">1 · Structure</p>
        <div className="grid gap-2 md:grid-cols-3" role="radiogroup" aria-label="Structure">
          {STRUCTURES.map((s) => (
            <button
              key={s.value}
              type="button"
              role="radio"
              aria-checked={structure === s.value}
              onClick={() => setStructure(s.value)}
              className={cn('ah-focus-ring grid gap-1 border p-3 text-left', structure === s.value ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
            >
              <span className="text-sm font-semibold text-hi">{s.label}</span>
              <span className="text-[11px] leading-snug text-md">{s.hint}</span>
            </button>
          ))}
        </div>
      </section>

      <section className="grid gap-2" aria-label="Template">
        <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">2 · The template</p>
        <div className="flex flex-wrap gap-1.5">
          {starters.map(([t, what]) => (
            <button key={t} type="button" onClick={() => setTemplate(t)} className="ah-focus-ring grid border border-border px-2 py-1 text-left hover:border-accent" title={what}>
              <code className="font-data text-[11px] text-hi">{t}</code>
              <span className="text-[10px] text-lo">{what}</span>
            </button>
          ))}
        </div>
        <div className="flex items-center justify-between gap-2">
          <span className="text-[11px] text-lo">Or describe the idea and let the AI Engineer write {spec.label.toLowerCase()} versions of it:</span>
          <Button size="sm" variant="ghost" onClick={() => setAiOpen((o) => !o)} aria-expanded={aiOpen}>
            {aiOpen ? 'Hide' : 'Write with AI'}
          </Button>
        </div>
        {aiOpen ? <AiWrite id="template" kind="alpha" settings={settings} structures={[structure]} use={fromAi} useLabel="Make a template" where="see New template → Write with AI" /> : null}
        <Textarea ref={area} rows={3} className="font-data text-sm" value={template} onChange={(e) => setTemplate(e.target.value)} placeholder={spec.fields.length === 1 ? 'rank(ts_delta({f1}, {w}))' : 'rank({f1}) - rank({f2})'} aria-label="Template text" />
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="text-[11px] text-lo">Insert:</span>
          {SLOTS.map(([slot, what]) => (
            <Button key={slot} size="sm" variant="outline" className="min-h-7 px-2 py-0 font-data text-[11px]" disabled={slot === '{f2}' && spec.fields.length === 1} onClick={() => insert(slot)} title={what}>
              {slot}
            </Button>
          ))}
        </div>
        {check && template.trim() ? (
          <div className="grid gap-1 border border-border bg-s2 px-3 py-2 text-xs">
            <p className="text-lo">
              For example: <code className="break-all font-data text-hi">{check.example}</code>
            </p>
            {problems.length ? (
              problems.map((p) => (
                <p key={p} className="text-danger-ink">
                  {p}
                </p>
              ))
            ) : (
              <p className="text-success-ink">
                Fits a {spec.label.toLowerCase()} template and compiles once filled.
              </p>
            )}
          </div>
        ) : null}
      </section>

      <section className="grid gap-3 md:grid-cols-2" aria-label="About it">
        <Field label="Name">
          <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="Analyst revisions against price" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Horizon">
            <NativeSelect value={horizon} onChange={(e) => setHorizon(e.target.value)}>
              <option value="">Not said</option>
              <option value="fast">Fast</option>
              <option value="medium">Medium</option>
              <option value="slow">Slow</option>
            </NativeSelect>
          </Field>
          <Field label="Windows {w}" hint="Empty: the usual grid">
            <Input value={windows} onChange={(e) => setWindows(e.target.value)} placeholder="5, 21, 63" className="font-data" />
          </Field>
        </div>
        <Field label="Why it should work" className="md:col-span-2">
          <Textarea rows={2} value={why} onChange={(e) => setWhy(e.target.value)} placeholder="The idea, the data it needs, and who is on the other side of the trade" />
        </Field>
      </section>

      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-3">
        <span className="flex items-center gap-2 text-xs text-lo">
          <Badge variant="neutral">{spec.label}</Badge>
          {spec.fields.length === 1 ? 'filled with one field at a time' : structure === 'singleDataset' ? 'filled with two fields of one dataset' : 'filled with fields from two datasets'}
        </span>
        <Button variant="accent" loading={busy} disabled={!template.trim() || !name.trim() || problems.length > 0} onClick={save}>
          Save template
        </Button>
      </div>
    </Card>
  );
}
