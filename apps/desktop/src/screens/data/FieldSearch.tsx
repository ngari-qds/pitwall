import { useEffect, useState } from 'react';
import { Badge, EmptyState, ErrorState, Field, Input, NativeSelect, Skeleton } from '@pitwall/ui';
import { Database, Search } from 'lucide-react';
import { api, errorMessage, type FieldHit, type ScopeStatus } from '../../ipc';
import { fmtInt } from '../../lib/format';

const kindVariant = (k: string) => (k === 'MATRIX' ? 'accent' : k === 'VECTOR' ? 'fire' : k === 'GROUP' ? 'gold' : 'neutral') as 'accent' | 'fire' | 'gold' | 'neutral';

/** Offline search over the synced catalog, in every scope or one the account may use. */
export function FieldSearch({ scopes, onSyncFields, initialQuery = '' }: { scopes: ScopeStatus[]; onSyncFields: (s: ScopeStatus) => void; initialQuery?: string }) {
  const withFields = scopes.filter((s) => s.fields > 0);
  const [kind, setKind] = useState('');
  const [query, setQuery] = useState(initialQuery);
  const [scopeLabel, setScopeLabel] = useState('');
  const [hits, setHits] = useState<FieldHit[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const scope = scopes.find((s) => s.label === scopeLabel) ?? null;

  useEffect(() => {
    if (!query.trim()) {
      setHits(null);
      setError(null);
      setLoading(false);
      return;
    }
    let current = true;
    setLoading(true);
    const id = setTimeout(() => {
      api
        .catalogSearch(query, scope ? scope.scope : null, 100, kind || undefined)
        .then((h) => {
          if (!current) return;
          setHits(h);
          setError(null);
        })
        .catch((e) => { if (current) setError(errorMessage(e)); })
        .finally(() => { if (current) setLoading(false); });
    }, 120);
    return () => { current = false; clearTimeout(id); };
  }, [query, scope, kind]);

  return (
    <div className="grid gap-6">
      <div className="grid grid-cols-1 gap-2 md:grid-cols-[minmax(0,3fr)_minmax(0,2fr)_minmax(7rem,1fr)]">
        <Field label="Search fields">
          <Input autoFocus placeholder="sentiment, rdipa, close…" value={query} onChange={(e) => setQuery(e.target.value)} />
        </Field>
        <Field label="Scope" hint={withFields.length ? undefined : 'No fields synced yet'}>
          <NativeSelect value={scopeLabel} onChange={(e) => setScopeLabel(e.target.value)}>
            <option value="">Every synced scope</option>
            {scopes.map((s) => (
              <option key={s.label} value={s.label}>
                {s.scope.region} · D{s.scope.delay} · {s.scope.universe}
                {s.fields ? ` (${fmtInt(s.fields)} fields)` : ' (no fields yet)'}
              </option>
            ))}
          </NativeSelect>
        </Field>
        <Field label="Field type"><NativeSelect value={kind} onChange={(e) => setKind(e.target.value)}>
          <option value="">All types</option><option value="MATRIX">Matrix</option><option value="VECTOR">Vector</option><option value="GROUP">Group</option>
        </NativeSelect></Field>
      </div>

      {error ? <ErrorState title="Search failed" body={error} /> : null}
      {!query.trim() ? (
        <EmptyState icon={<Search aria-hidden="true" />} title="Find a field" body="Words match field ids and descriptions; partial words work. Pick a scope to see coverage and crowding there." />
      ) : loading && !hits ? (
        <Skeleton className="h-64" />
      ) : hits && hits.length === 0 ? (
        <EmptyState
          icon={<Database aria-hidden="true" />}
          title="No matching fields"
          body={scope && scope.fields === 0 ? 'This scope has no fields synced yet.' : 'Nothing matches in the synced catalog.'}
          actionLabel={scope && scope.fields === 0 ? 'Sync its fields' : undefined}
          onAction={scope && scope.fields === 0 ? () => onSyncFields(scope) : undefined}
        />
      ) : hits ? (
        <div className="border border-border bg-s1">
          <table className="w-full table-fixed border-collapse text-sm">
            <thead className="bg-s2">
              <tr>
                {[
                  ['Field', ''],
                  ['Type', 'w-24'],
                  ['Dataset', 'hidden w-36 md:table-cell'],
                  ['Coverage', 'w-24 text-right'],
                  ['Users', 'hidden w-20 text-right lg:table-cell'],
                  ['Alphas', 'hidden w-24 text-right lg:table-cell'],
                ].map(([h, c]) => (
                  <th key={h} className={`border-b border-border px-3 py-2.5 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo ${c}`}>{h}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {hits.map((h) => (
                <tr key={h.id} className="border-b border-border align-top last:border-0 hover:bg-s2">
                  <td className="px-3 py-2.5">
                    <span className="block break-all font-data text-xs text-hi">{h.id}</span>
                    {h.description ? <span className="mt-0.5 block break-words text-xs text-md">{h.description}</span> : null}
                    <span className="mt-0.5 block break-all font-data text-[11px] text-lo md:hidden">{h.datasetId ?? ''}</span>
                  </td>
                  <td className="px-3 py-2.5"><Badge variant={kindVariant(h.kind)}>{h.kind}</Badge></td>
                  <td className="hidden break-all px-3 py-2.5 font-data text-xs text-md md:table-cell">{h.datasetId ?? '—'}</td>
                  <td className="px-3 py-2.5 text-right font-data text-xs text-hi">{h.coverage === null ? '—' : `${Math.round(h.coverage * 100)}%`}</td>
                  <td className="hidden px-3 py-2.5 text-right font-data text-xs text-hi lg:table-cell">{h.userCount === null ? '—' : fmtInt(h.userCount)}</td>
                  <td className="hidden px-3 py-2.5 text-right font-data text-xs text-hi lg:table-cell">{h.alphaCount === null ? '—' : fmtInt(h.alphaCount)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
    </div>
  );
}
