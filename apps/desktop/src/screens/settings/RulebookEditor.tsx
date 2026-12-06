import { Fragment, useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Input, Skeleton, Tabs } from '@pitwall/ui';
import { Download, RotateCcw } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type AdvisorReport, type RulebookView, type Threshold } from '../../ipc';
import { fmtTime } from '../mission/shared';

type View = 'thresholds' | 'priors' | 'rules';

const OP: Record<Threshold['op'], string> = { '>=': '≥', '>': '>', '<=': '≤', '<': '<' };

function when(t: Threshold): string {
  const parts: string[] = [];
  if (t.regions.length) parts.push(t.regions.join('/'));
  if (t.delay != null) parts.push(`D${t.delay}`);
  if (t.consultant != null) parts.push(t.consultant ? 'consultants' : 'users');
  return parts.join(' · ') || 'everyone';
}

/** An inline editor for one entry: a new value and the reason, kept with the change. */
function EditRow({ id, current, list, onSave, onCancel }: { id: string; current: string; list?: boolean; onSave: (value: unknown, reason: string) => Promise<void>; onCancel: () => void }) {
  const [value, setValue] = useState(current);
  const [reason, setReason] = useState('');
  return (
    <form
      className="flex flex-wrap items-end gap-2 bg-s1 p-2"
      onSubmit={async (e) => {
        e.preventDefault();
        const v = list ? value.split(/[,\s]+/).map((x) => x.trim().toUpperCase()).filter(Boolean) : Number(value);
        await onSave(v, reason);
      }}
    >
      <Input className="w-40" value={value} onChange={(e) => setValue(e.target.value)} aria-label={`New value for ${id}`} placeholder={list ? 'MARKET, SECTOR' : 'value'} />
      <Input className="min-w-0 flex-1 basis-48" value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Why (for example: BRAIN's check now says 1.59)" aria-label="Reason" />
      <Button type="submit" size="sm" variant="accent" disabled={!value.trim()}>
        Save
      </Button>
      <Button size="sm" variant="ghost" onClick={onCancel}>
        Cancel
      </Button>
    </form>
  );
}

/**
 * The rulebook: BRAIN's thresholds, priors and region rules as data, with their sources. Entries
 * BRAIN's own checks contradict are flagged; any entry can be edited with a reason (kept with its
 * history) or returned to the shipped value. The rulebook explains and pre-checks; BRAIN decides.
 */
export function RulebookEditor() {
  const [v, setV] = useState<RulebookView | null>(null);
  const [report, setReport] = useState<AdvisorReport | null>(null);
  const [view, setView] = useState<View>('thresholds');
  const [editing, setEditing] = useState<string | null>(null);
  const load = useCallback(() => {
    api.rulebookView().then(setV).catch((e) => toast.error(errorMessage(e)));
    api.advisorReport().then(setReport).catch(() => setReport(null));
  }, []);
  useEffect(load, [load]);

  async function save(id: string, value: unknown, reason: string) {
    try {
      setV(await api.ruleEdit(id, value, reason));
      setEditing(null);
      toast.success(value === null ? `${id} is back to the shipped value` : `${id} updated`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  async function exportBook() {
    try {
      const text = await api.rulebookExport();
      const url = URL.createObjectURL(new Blob([text], { type: 'application/toml' }));
      const a = document.createElement('a');
      a.href = url;
      a.download = `pitwall-rulebook-${v?.book.version ?? 'export'}.toml`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  if (!v) return <Skeleton className="h-48" />;
  const edited = new Map(v.edits.map((e) => [e.ruleId, e]));
  const pct = (x: number | null) => (x == null ? '—' : `${Math.round(x * 100)}%`);
  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">
          Version {v.book.version} · {v.edits.length} edit(s) of yours · BRAIN's own checks always decide
        </p>
        <Button size="sm" variant="outline" onClick={exportBook}>
          <Download className="h-3.5 w-3.5" aria-hidden="true" /> Export TOML
        </Button>
      </div>
      {v.stale.length ? (
        <Callout tone="gold" title="BRAIN disagrees with these entries">
          <ul className="grid gap-1">
            {v.stale.map((s) => (
              <li key={`${s.id}${s.region}${s.delay}`} className="flex flex-wrap items-center gap-2">
                <span className="font-data">{s.id}</span>: rulebook {s.rulebook}, BRAIN reported {s.brain} in {s.region}·D{s.delay} ({s.alphas} alpha{s.alphas === 1 ? '' : 's'}, {fmtTime(s.latest)})
                <Button size="sm" variant="ghost" onClick={() => save(s.id, s.brain, `BRAIN's check reported ${s.brain} in ${s.region}·D${s.delay}`)}>
                  Use {s.brain}
                </Button>
              </li>
            ))}
          </ul>
        </Callout>
      ) : null}
      {v.skipped.map((s) => (
        <p key={s} className="text-xs text-gold-ink">
          Edit no longer applies: {s}
        </p>
      ))}
      <Tabs<View>
        value={view}
        onChange={setView}
        label="Rulebook"
        tabs={[
          { value: 'thresholds', label: 'Thresholds', badge: <Badge variant="neutral">{v.book.thresholds.length}</Badge> },
          { value: 'priors', label: 'Priors', badge: <Badge variant="neutral">{v.book.priors.length + v.book.settings.length}</Badge> },
          { value: 'rules', label: 'Rules and notes', badge: <Badge variant="neutral">{v.book.rules.length + v.book.notes.length}</Badge> },
        ]}
      />
      {view === 'thresholds' ? (
        <div className="border border-border">
          <table className="w-full table-fixed border-collapse text-sm">
            <thead className="bg-s2">
              <tr>
                <th className="border-b border-border px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Entry</th>
                <th className="w-24 border-b border-border px-2 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Limit</th>
                <th className="hidden w-40 border-b border-border px-2 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo md:table-cell">For</th>
                <th className="w-28 border-b border-border px-2 py-2" />
              </tr>
            </thead>
            <tbody>
              {v.book.thresholds.map((t) => (
                <Fragment key={t.id}>
                  <tr className="border-b border-border align-top last:border-0">
                    <td className="px-3 py-2">
                      <span className="block break-all font-data text-xs text-hi">
                        {t.id} {edited.has(t.id) ? <Badge variant="accent">yours</Badge> : null}
                      </span>
                      <span className="block break-words text-[11px] text-lo">
                        {t.check} · {t.source}
                        {t.note ? ` · ${t.note}` : ''}
                      </span>
                      {edited.get(t.id)?.reason ? <span className="block text-[11px] text-accent-ink">{edited.get(t.id)!.reason}</span> : null}
                    </td>
                    <td className="px-2 py-2 font-data text-xs text-hi">
                      {OP[t.op]} {t.value}
                    </td>
                    <td className="hidden px-2 py-2 text-xs text-md md:table-cell">{when(t)}</td>
                    <td className="px-2 py-2 text-right">
                      <span className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" onClick={() => setEditing(editing === t.id ? null : t.id)}>
                          Edit
                        </Button>
                        {edited.has(t.id) ? (
                          <Button size="sm" variant="ghost" aria-label={`Reset ${t.id}`} title="Back to the shipped value" onClick={() => save(t.id, null, 'reset')}>
                            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
                          </Button>
                        ) : null}
                      </span>
                    </td>
                  </tr>
                  {editing === t.id ? (
                    <tr className="border-b border-border">
                      <td colSpan={4} className="p-1">
                        <EditRow id={t.id} current={String(t.value)} onSave={(val, r) => save(t.id, val, r)} onCancel={() => setEditing(null)} />
                      </td>
                    </tr>
                  ) : null}
                </Fragment>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
      {view === 'priors' ? (
        <div className="grid gap-2">
          {report ? (
            <p className="text-xs text-md">
              Your alphas whose neutralization matched the prior kept {pct(report.matchingRetention)} of their Sharpe out of sample ({report.matching}); the others kept {pct(report.otherRetention)} ({report.other}). {report.note}
            </p>
          ) : null}
          <ul className="grid gap-2 md:grid-cols-2">
            {v.book.priors.map((p) => {
              const id = `prior:${p.category}`;
              return (
                <li key={p.category} className="grid gap-1 border border-border p-3">
                  <span className="flex items-center justify-between gap-2">
                    <span className="text-sm text-hi">
                      {p.category} {edited.has(id) ? <Badge variant="accent">yours</Badge> : null}
                    </span>
                    <Button size="sm" variant="ghost" onClick={() => setEditing(editing === id ? null : id)}>
                      Edit
                    </Button>
                  </span>
                  <span className="font-data text-xs text-accent-ink">{p.neutralization.join(' › ') || 'test it'}</span>
                  <span className="text-[11px] text-md">{p.reason}</span>
                  <span className="text-[10px] text-lo">{p.source}</span>
                  {editing === id ? <EditRow id={id} current={p.neutralization.join(', ')} list onSave={(val, r) => save(id, val, r)} onCancel={() => setEditing(null)} /> : null}
                </li>
              );
            })}
            {v.book.settings.map((s) => (
              <li key={s.setting} className="grid gap-1 border border-dashed border-border p-3">
                <span className="text-sm text-hi">{s.setting}</span>
                <span className="font-data text-xs text-accent-ink">
                  {String(s.value)}
                  {s.low != null && s.high != null ? ` (${s.low}–${s.high})` : ''}
                </span>
                <span className="text-[11px] text-md">{s.reason}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {view === 'rules' ? (
        <ul className="grid gap-2">
          {v.book.rules.map((r) => (
            <li key={r.id} className="flex flex-wrap items-start gap-2 text-sm">
              <Badge variant="danger">RULE</Badge>
              <span className="min-w-0 flex-1 text-md">
                {r.text} <span className="text-[11px] text-lo">{r.regions.length ? r.regions.join(', ') : 'everywhere'} · {r.source}</span>
              </span>
            </li>
          ))}
          {v.book.notes.map((n) => (
            <li key={n.text} className="flex flex-wrap items-start gap-2 text-sm">
              <Badge variant="neutral">NOTE</Badge>
              <span className="min-w-0 flex-1 text-md">
                {n.text} <span className="text-[11px] text-lo">{n.regions.join(', ')} · {n.source}</span>
              </span>
            </li>
          ))}
          {v.book.ladder ? (
            <li className="text-xs text-lo">
              IS ladder: {v.book.ladder.pass.length ? v.book.ladder.pass.map(([y, s]) => `${y}y ≥ ${s}`).join(' · ') : 'not set'}. {v.book.ladder.note}
            </li>
          ) : null}
        </ul>
      ) : null}
    </div>
  );
}
