import { useState } from 'react';
import toast from 'react-hot-toast';
import { Button, Card, Field, Input, NativeSelect, Textarea } from '@pitwall/ui';
import { X } from 'lucide-react';
import { api, errorMessage, type AlphaRow, type EditReport, type PropertyEdit } from '../../ipc';
import { COLORS } from './AlphaFacts';

const KEEP = '__keep__';
const split = (s: string) => s.split(/[\s,]+/).map((t) => t.trim()).filter(Boolean);

/**
 * One edit for many alphas, set on BRAIN one alpha at a time: a colour, tags added or removed (other
 * tags stay), a name or a description. Each alpha's outcome is shown; one refusal does not stop the
 * rest.
 */
export function BulkEdit({ rows, onClose, onDone }: { rows: AlphaRow[]; onClose: () => void; onDone: () => void }) {
  const [color, setColor] = useState(KEEP);
  const [add, setAdd] = useState('');
  const [remove, setRemove] = useState<string[]>([]);
  const [name, setName] = useState('');
  const [setNameToo, setSetNameToo] = useState(false);
  const [description, setDescription] = useState('');
  const [setDescriptionToo, setSetDescriptionToo] = useState(false);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<EditReport | null>(null);

  const tagsInUse = [...new Set(rows.flatMap((r) => r.tags))].sort();
  const edit: PropertyEdit = {};
  if (color !== KEEP) edit.color = color;
  if (split(add).length) edit.addTags = split(add);
  if (remove.length) edit.removeTags = remove;
  if (setNameToo) edit.name = name;
  if (setDescriptionToo) edit.description = description;
  const empty = Object.keys(edit).length === 0;
  const supers = rows.filter((r) => r.kind === 'SUPER').length;

  async function apply() {
    setBusy(true);
    try {
      const r = await api.alphasEdit(
        rows.map((x) => x.alphaId),
        edit,
      );
      setReport(r);
      if (r.failed) toast.error(`Changed ${r.changed}; ${r.failed} not`);
      else toast.success(`Changed ${r.changed} alpha${r.changed === 1 ? '' : 's'} on BRAIN`);
      onDone();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card className="grid gap-4 p-5">
      <div className="flex items-start justify-between gap-4">
        <div>
          <span className="mb-3 block h-px w-10 bg-accent" aria-hidden="true" />
          <h3 className="font-display text-2xl font-bold uppercase leading-none text-hi">Edit · {rows.length} alphas</h3>
          <p className="mt-1 text-xs text-md">Set on BRAIN one alpha at a time, paced; only what you change here is sent.</p>
        </div>
        <Button variant="ghost" size="icon" onClick={onClose} aria-label="Close the editor">
          <X className="h-4 w-4" aria-hidden="true" />
        </Button>
      </div>
      <div className="grid gap-4 md:grid-cols-2">
        <Field label="Colour">
          <NativeSelect value={color} onChange={(e) => setColor(e.target.value)}>
            <option value={KEEP}>Leave as it is</option>
            <option value="NONE">Clear the colour</option>
            {COLORS.map((c) => (
              <option key={c} value={c}>
                {c.toLowerCase()}
              </option>
            ))}
          </NativeSelect>
        </Field>
        <Field label="Add tags" hint="Separated by spaces or commas; other tags stay">
          <Input value={add} onChange={(e) => setAdd(e.target.value)} placeholder="momentum q4-batch" className="font-data" />
        </Field>
        <Field label="Remove tags" hint={tagsInUse.length ? 'The tags these alphas carry' : 'These alphas carry no tags'}>
          <div className="flex min-h-9 flex-wrap items-center gap-1">
            {tagsInUse.map((t) => {
              const on = remove.includes(t);
              return (
                <button key={t} type="button" aria-pressed={on} onClick={() => setRemove(on ? remove.filter((x) => x !== t) : [...remove, t])} className={`ah-focus-ring border px-1.5 py-0.5 font-data text-[11px] ${on ? 'border-danger bg-danger/10 text-danger-ink line-through' : 'border-border text-md hover:text-hi'}`}>
                  {t}
                </button>
              );
            })}
          </div>
        </Field>
        <Field label="Name">
          <div className="flex items-center gap-2">
            <input type="checkbox" checked={setNameToo} onChange={(e) => setSetNameToo(e.target.checked)} aria-label="Set the name" className="h-4 w-4 accent-accent" />
            <Input value={name} onChange={(e) => setName(e.target.value)} disabled={!setNameToo} placeholder={setNameToo ? 'Empty clears it' : 'Leave as it is'} />
          </div>
        </Field>
        <Field label="Description" hint={supers ? `${supers} SuperAlpha(s) keep theirs: it is set on BRAIN's site` : 'Idea · Data · Operators'} className="md:col-span-2">
          <div className="flex items-start gap-2">
            <input type="checkbox" checked={setDescriptionToo} onChange={(e) => setSetDescriptionToo(e.target.checked)} aria-label="Set the description" className="mt-2 h-4 w-4 accent-accent" />
            <Textarea value={description} onChange={(e) => setDescription(e.target.value)} disabled={!setDescriptionToo} rows={2} placeholder={setDescriptionToo ? 'Empty clears it' : 'Leave as it is'} className="text-xs" />
          </div>
        </Field>
      </div>
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-3">
        <p className="text-xs text-lo">{rows.length} request{rows.length === 1 ? '' : 's'} to BRAIN, never a simulation.</p>
        <Button variant="accent" onClick={apply} loading={busy} disabled={empty}>
          Apply to {rows.length} alpha{rows.length === 1 ? '' : 's'}
        </Button>
      </div>
      {report ? (
        <ul className="grid max-h-40 gap-0.5 overflow-y-auto border border-border p-2 text-xs" aria-label="What happened to each alpha">
          {report.outcomes.map((o) => (
            <li key={o.alphaId} className="flex gap-2">
              <span className={o.ok ? 'text-success-ink' : 'text-danger-ink'}>{o.ok ? '✓' : '✗'}</span>
              <span className="font-data text-hi">{o.alphaId}</span>
              {o.note ? <span className="truncate text-lo">{o.note}</span> : null}
            </li>
          ))}
        </ul>
      ) : null}
    </Card>
  );
}
