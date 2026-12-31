import { useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, Input, cn } from '@pitwall/ui';
import { api, errorMessage, type SpcRemote, type SpcRemoteCoverage } from '../../ipc';

function RemoteRow({ row, reload }: { row: SpcRemote['results'][number]; reload: () => void }) {
  const [weight, setWeight] = useState(String(row.weight));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const valid = /^(?:0(?:\.\d{1,2})?|1(?:\.0{1,2})?)$/.test(weight);
  async function apply() {
    setBusy(true);
    setError(null);
    try {
      await api.spcWeightLive(row.id, Number(weight), true);
      reload();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="grid min-w-0 content-start gap-2 border border-border bg-s1 p-3">
      <div className="flex flex-wrap items-center gap-3">
        <div className="min-w-32 flex-1">
          <p className="break-words text-base font-semibold text-hi">{row.name}</p>
          <p className="mt-1 text-sm text-md">{[row.modelFamily, row.updateFrequency].filter(Boolean).join(' · ')}</p>
        </div>
        {row.status ? <Badge variant={/failed|unstable/i.test(row.status) ? 'danger' : 'neutral'}>{row.status}</Badge> : null}
        {row.legacySample ? <Badge variant="neutral">Legacy sample</Badge> : null}
        {row.status === 'Failed' || row.status === 'Unstable Output' ? (
          <Button size="sm" variant="ghost" onClick={() => setWeight('0')}>Set zero</Button>
        ) : null}
        <Input aria-label={`Weight for ${row.name}`} className="w-24" inputMode="decimal" value={weight}
          onChange={(e) => setWeight(e.target.value)} />
        <Button size="sm" variant="outline" loading={busy}
          disabled={!valid || Number(weight) === Number(row.weight)} onClick={() => void apply()}>Apply weight</Button>
      </div>
      {row.prompt || row.sampleOutput ? <details className="text-sm text-md">
        <summary className="cursor-pointer text-hi">Prompt and sample output</summary>
        {row.prompt ? <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap">{row.prompt}</pre> : null}
        {row.sampleOutput ? <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap">{row.sampleOutput}</pre> : null}
      </details> : null}
      {error ? <Callout tone="danger">{error}</Callout> : null}
    </div>
  );
}

export function SpcRemotePanel({ version = 0 }: { version?: number }) {
  const [remote, setRemote] = useState<SpcRemote | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [offset, setOffset] = useState(0);
  const [refresh, setRefresh] = useState(0);
  const [coverage, setCoverage] = useState<SpcRemoteCoverage | null>(null);
  const [checkingCoverage, setCheckingCoverage] = useState(false);
  const [coverageError, setCoverageError] = useState<string | null>(null);
  async function auditCoverage() {
    setCheckingCoverage(true);
    setCoverageError(null);
    try {
      setCoverage(await api.spcRemoteCoverage());
    } catch (e) {
      setCoverageError(errorMessage(e));
    } finally {
      setCheckingCoverage(false);
    }
  }
  useEffect(() => {
    let active = true;
    setRemote(null);
    setError(null);
    api.spcRemote(offset)
      .then((result) => { if (active) setRemote(result); })
      .catch((err) => { if (active) setError(errorMessage(err)); });
    return () => { active = false; };
  }, [offset, refresh, version]);
  return (
    <Card flat className="grid w-full min-w-0 gap-3 p-3 text-hi">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-lg font-semibold text-hi">BRAIN submissions{remote ? ` · ${remote.count}` : ''}</h3>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" loading={checkingCoverage} disabled={checkingCoverage} onClick={auditCoverage}>Audit segment coverage</Button>
          <Button size="sm" variant="outline" loading={!remote && !error} disabled={!remote && !error} onClick={() => { setCoverage(null); setRefresh((n) => n + 1); }}>Refresh submissions</Button>
        </div>
      </div>
      {coverageError ? <Callout tone="danger">{coverageError}</Callout> : null}
      {coverage ? (
        <Callout title={coverage.usableSamples ? `${Object.keys(coverage.segments).length} / 5 segments from current-format samples` : 'Current-format coverage unavailable'} tone={Object.keys(coverage.segments).length >= 5 ? 'success' : 'accent'}>
          {Object.keys(coverage.segments).length > 0 ? <p>{Object.entries(coverage.segments).map(([name, prompts]) => `${name} (${prompts})`).join(' · ')}</p> : null}
          <p>{coverage.reviewed} BRAIN submissions · {coverage.activeSubmissions} active with positive weight · {coverage.usableSamples} count toward this estimate.</p>
          <p>{coverage.uniqueInstruments} distinct instruments · {coverage.unclassifiedInstruments} without a confirmed sector classification.</p>
          <p>{coverage.legacySamples} legacy samples excluded from comparison · {coverage.legacyActive} active with positive weight.</p>
          <p>Other active entries had {coverage.missingSamples} missing samples and {coverage.unrecognizedSamples} samples that did not pass the current format checks.</p>
        </Callout>
      ) : null}
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {remote?.results.length ? <div className={cn('grid min-w-0 items-start gap-2', remote.results.length > 1 && 'lg:grid-cols-2')}>
        {remote.results.map((row) => <RemoteRow key={row.id} row={row} reload={() => { setCoverage(null); setRefresh((n) => n + 1); }} />)}
      </div> : null}
      {remote && !remote.results.length ? <p className="text-sm text-md">BRAIN has no submissions on this page.</p> : null}
      {remote?.form?.modelFamily?.choices?.length ? <details className="border-t border-border pt-3 text-sm text-md">
        <summary className="cursor-pointer text-hi">Current BRAIN model IDs</summary>
        {remote.form.modelFamily.choices.map((family) => <div className="mt-2" key={family.label}>
          <p>{family.label}</p>
          {family.items.map((item) => <code className="block select-all" key={item.value}>{item.value}</code>)}
        </div>)}
      </details> : null}
      <div className="flex gap-2">
        <Button size="sm" variant="ghost" disabled={!offset || !remote} onClick={() => setOffset(Math.max(0, offset - 25))}>Previous</Button>
        <Button size="sm" variant="ghost" disabled={!remote || offset + remote.results.length >= remote.count || !remote.results.length}
          onClick={() => setOffset(offset + 25)}>Next</Button>
      </div>
    </Card>
  );
}
