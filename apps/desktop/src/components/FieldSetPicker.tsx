import { useEffect, useState } from 'react';
import { Button, NativeSelect } from '@pitwall/ui';
import toast from 'react-hot-toast';
import { api, errorMessage, type CatalogScope, type FieldSet, type ScopeField } from '../ipc';

export function FieldSetPicker({ scope, onLoad, eligible }: {
  scope: CatalogScope;
  onLoad: (fields: string[]) => void;
  eligible?: (field: ScopeField) => boolean;
}) {
  const [sets, setSets] = useState<FieldSet[]>([]);
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  useEffect(() => {
    let active = true;
    api.fieldSets().then((next) => { if (active) setSets(next); })
      .catch((error) => { if (active) setProblem(errorMessage(error)); });
    return () => { active = false; };
  }, []);

  async function load() {
    const selected = sets.find((set) => set.name === name);
    if (!selected) return;
    setBusy(true);
    setProblem('');
    try {
      const catalog = new Map((await api.scopeFields(scope, [])).map((field) => [field.id, field]));
      const usable = selected.fields.filter((id) => {
        const field = catalog.get(id);
        return field && (!eligible || eligible(field));
      });
      if (!usable.length) {
        setProblem('This set has no usable fields in the current scope.');
        return;
      }
      onLoad(usable);
      if (usable.length < selected.fields.length) {
        toast(`Loaded ${usable.length} fields. ${selected.fields.length - usable.length} are unavailable or incompatible in this scope.`);
      }
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  if (!sets.length && !problem) return null;
  return <div className="grid gap-1">
    {sets.length ? <div className="flex gap-2">
      <NativeSelect aria-label="Saved field set" className="min-w-0 flex-1" value={name} disabled={busy} onChange={(event) => setName(event.target.value)}>
        <option value="">Saved field sets</option>
        {sets.map((set) => <option key={set.name} value={set.name}>{set.name} ({set.fields.length})</option>)}
      </NativeSelect>
      <Button size="sm" variant="outline" loading={busy} disabled={!name || busy} onClick={() => void load()}>Load fields</Button>
    </div> : null}
    {problem ? <p className="text-xs text-danger-ink" role="alert">{problem}</p> : null}
  </div>;
}
