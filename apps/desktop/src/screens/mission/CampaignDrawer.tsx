import { useEffect, useState } from 'react';
import { Badge, Button, Field, Input, KeyValue, NativeSelect } from '@pitwall/ui';
import { FileText, FolderOpen, HelpCircle, Pause, PencilLine, Play } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type CampaignDetail, type CandidateTimeline, type PlannedCampaign, type StageName } from '../../ipc';
import { Drawer } from '../../components/Drawer';
import { ExperimentDrawer } from '../../components/ExperimentHistory';
import { fmtInt } from '../../lib/format';
import { Dialog, FunnelBars, STRUCTURE_LABEL, StatusBadge } from './shared';
import { useScreenActive } from '../../lib/screenActive';
import { CampaignEditor, problems } from './PlanEditor';
import { AlphaActions, metricsOf } from '../../components/AlphaActions';
import { SimulationJobActions } from '../../components/SimulationJobActions';

const STAGES: StageName[] = ['proposed', 'queued', 'simulating', 'simulated', 'screened', 'local', 'robust', 'shortlisted', 'described', 'parked', 'rejected'];

/**
 * One campaign: its spec, bandit arms and every candidate with its stage; dossiers on click. A
 * campaign that is not running can be amended: the same editor as the plan, saved as a new spec
 * version kept with its reason (earlier versions and the candidates made under them stay).
 */
export function CampaignDrawer({ id, onClose, onDossier }: { id: string; onClose: () => void; onDossier: (candidateId: string) => void }) {
  const [why, setWhy] = useState<string | null>(null);
  const screenActive = useScreenActive();
  const [detail, setDetail] = useState<CampaignDetail | null>(null);
  const [stage, setStage] = useState<StageName | ''>('');
  const [amending, setAmending] = useState<PlannedCampaign | null>(null);
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<string | null>(null);
  const [experimentOpen, setExperimentOpen] = useState(false);
  useEffect(() => {
    if (!screenActive) return;
    let alive = true;
    const load = () =>
      api
        .campaignDetail(id)
        .then((d) => alive && setDetail(d))
        .catch((e) => toast.error(errorMessage(e)));
    load();
    const t = setInterval(load, 3000);
    return () => {
      alive = false;
      clearInterval(t);
    };
  }, [id, screenActive]);
  const rows = (detail?.candidates ?? []).filter((c) => !stage || c.stage === stage);
  const campaign = detail?.card.campaign;
  const running = campaign?.status === 'running';

  function amend() {
    if (!detail || !campaign) return;
    setAmending({ name: campaign.name, objective: campaign.objective, why: '', spec: structuredClone(detail.spec) });
    setReason('');
  }
  async function control(action: () => Promise<unknown>) {
    setBusy(true);
    try {
      await action();
      setDetail(await api.campaignDetail(id));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function writeReport() {
    setBusy(true);
    try {
      const x = await api.campaignReport(id);
      setReport(x.path);
      toast.success(`Report written to ${x.path}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function save() {
    if (!amending || !campaign) return;
    const before = campaign.specVersion;
    setBusy(true);
    try {
      const next = await api.campaignAmend(id, amending.name, amending.objective, amending.spec, reason);
      setDetail(next);
      setAmending(null);
      toast.success(next.card.campaign.specVersion !== before ? `Saved as spec version ${next.card.campaign.specVersion}` : 'Saved');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  if (detail && campaign && amending) {
    const issues = problems(amending.spec);
    const changed = JSON.stringify(amending.spec) !== JSON.stringify(detail.spec);
    return (
      <Dialog title={`Amend · ${campaign.name}`} onClose={() => setAmending(null)} wide>
        <div className="-mt-2 grid gap-3">
          <CampaignEditor index={0} campaign={amending} onChange={(f) => setAmending((a) => (a ? f(structuredClone(a)) : a))} issues={issues} kindLocked={campaign.startedAt !== null} />
          <div className="grid items-end gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
            <Field label="Objective">
              <Input value={amending.objective} onChange={(e) => setAmending({ ...amending, objective: e.target.value })} />
            </Field>
            <Field label="Why it changes">
              <Input value={reason} onChange={(e) => setReason(e.target.value)} placeholder={changed ? 'Kept with the new version in the journal' : 'Nothing in the spec has changed yet'} disabled={!changed} />
            </Field>
            <div className="flex gap-2">
              <Button variant="ghost" onClick={() => setAmending(null)}>Cancel</Button>
              <Button variant="accent" loading={busy} disabled={issues.length > 0 || (changed && !reason.trim())} onClick={save}>
                {changed ? `Save as v${campaign.specVersion + 1}` : 'Save'}
              </Button>
            </div>
          </div>
          <p className="text-[11px] text-lo">
            Version {campaign.specVersion} stays on record with the candidates made under it; the campaign carries on with the new version when it runs again.
          </p>
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog title={detail?.card.campaign.name ?? 'Campaign'} onClose={onClose} wide>
      {detail ? (
        <div className="grid gap-5">
          {campaign && (running || campaign.status === 'paused') ? <div className="flex flex-wrap items-center gap-2">
            <SimulationJobActions
              key={id}
              process={{ id, source: 'campaign', campaignId: id, processPaused: campaign.status === 'paused', waiting: 1, running: 0, done: 0, failed: 0, cancelled: 0 }}
              busy={busy}
              onAction={control}
            />
          </div> : null}
          <div className="grid gap-5 lg:grid-cols-2">
            <KeyValue
              items={[
                { label: 'Status', value: <StatusBadge status={detail.card.campaign.status} /> },
                { label: 'Scope', value: `${detail.spec.scope.region}·${detail.spec.scope.delay}·${detail.spec.scope.universe}` },
                {
                  label: 'Spec version',
                  value: (
                    <span className="flex flex-wrap items-center gap-2">
                      v{detail.card.campaign.specVersion}
                      {running ? (
                        <Button size="sm" variant="outline" className="min-h-7 py-0" disabled={busy} onClick={() => void control(() => api.campaignAction(id, 'pause'))} title="A running campaign is paused before it is amended">
                          <Pause className="h-3.5 w-3.5" aria-hidden="true" /> Pause to amend
                        </Button>
                      ) : (
                        <Button size="sm" variant="outline" className="min-h-7 py-0" onClick={amend}>
                          <PencilLine className="h-3.5 w-3.5" aria-hidden="true" /> Amend
                        </Button>
                      )}
                    </span>
                  ),
                },
                { label: 'Simulations', value: `${fmtInt(detail.card.campaign.simsUsed)} of ${fmtInt(detail.card.budget)}` },
                { label: 'Structure mix', value: detail.spec.structures.map((s) => `${STRUCTURE_LABEL[s.structure]} ${Math.round(s.share * 100)}%`).join(' · ') },
                { label: 'Categories', value: detail.spec.categories.join(', ') || 'any' },
                { label: 'Gates', value: `Sharpe ≥ ${detail.spec.gates.minSharpe} · fitness ≥ ${detail.spec.gates.minFitness} · deflated ≥ ${detail.spec.gates.minDeflated} · self-corr < ${detail.spec.gates.maxSelfCorrelation}` },
              ]}
            />
            <div>
              <FunnelBars funnel={detail.card.funnel} rejections={detail.card.rejections} />
              {detail.arms.length ? (
                <div className="mt-4">
                  <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Bandit arms (successes / tries)</p>
                  <ul className="mt-2 grid gap-1 text-xs text-md">
                    {[...detail.arms].sort((a, b) => b.pulls - a.pulls).slice(0, 8).map((a) => (
                      <li key={a.arm} className="flex justify-between gap-3"><span className="truncate font-data">{a.arm}</span><span className="font-data text-hi">{a.rewards} / {a.pulls}</span></li>
                    ))}
                  </ul>
                </div>
              ) : null}
            </div>
          </div>
          <div className="flex items-center justify-between gap-3">
            <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{fmtInt(rows.length)} candidates</p>
            <span className="ml-auto flex items-center gap-1">
              <Button size="sm" variant="ghost" onClick={() => setExperimentOpen(true)}>Experiment record</Button>
              <Button size="sm" variant="ghost" disabled={busy} onClick={writeReport} title="Spec versions, budget, funnel, best candidates and journal, as Markdown in the exports folder">
                <FileText className="h-4 w-4" aria-hidden="true" /> Report
              </Button>
              {report ? (
                <Button size="sm" variant="ghost" onClick={() => api.revealFile(report).catch((e) => toast.error(errorMessage(e)))} aria-label="Show the report in its folder">
                  <FolderOpen className="h-4 w-4" aria-hidden="true" />
                </Button>
              ) : null}
            </span>
            <NativeSelect className="max-w-[12rem]" value={stage} onChange={(e) => setStage(e.target.value as StageName | '')} aria-label="Filter by stage">
              <option value="">every stage</option>
              {STAGES.map((s) => <option key={s} value={s}>{s}</option>)}
            </NativeSelect>
          </div>
          <div className="max-h-[50vh] overflow-y-auto border border-border">
            <table className="w-full table-fixed text-left text-xs">
              <thead className="sticky top-0 bg-s1 font-body text-[10px] uppercase tracking-widest text-lo">
                <tr><th className="w-36 p-2">Stage</th><th className="hidden w-32 p-2 md:table-cell">Structure</th><th className="p-2">Expression</th><th className="w-14 p-2 text-right">Score</th><th className="w-56 p-2" /></tr>
              </thead>
              <tbody>
                {rows.slice(0, 300).map((c) => (
                  <tr key={c.id} className="border-t border-border/60">
                    <td className="p-2">
                      <Badge variant={c.stage === 'rejected' ? 'neutral' : ['described', 'shortlisted'].includes(c.stage) ? 'success' : 'accent'}>{c.stage}</Badge>
                      {c.rejectGate ? <span className="ml-1 text-lo">at {c.rejectGate}</span> : null}
                    </td>
                    <td className="hidden p-2 text-md md:table-cell">{c.structure ? STRUCTURE_LABEL[c.structure] : '—'}</td>
                    <td className="truncate p-2 font-data text-hi" title={c.expression}>{c.expression}</td>
                    <td className="p-2 text-right font-data">{c.score?.toFixed(2) ?? ''}</td>
                    <td className="p-2 text-right">
                      <AlphaActions alphaId={c.alphaId} expression={c.expression} passes={['robust', 'shortlisted', 'described'].includes(c.stage)} submit={['robust', 'shortlisted', 'described'].includes(c.stage)} {...metricsOf(c.metrics)} />
                      {c.stage === 'rejected' ? (
                        <Button size="sm" variant="ghost" onClick={() => setWhy(c.id)} title="What stopped it, the repairs tried since, and the next one worth trying">
                          <HelpCircle className="h-3.5 w-3.5" aria-hidden="true" /> Why
                        </Button>
                      ) : null}
                      <Button size="sm" variant="ghost" onClick={() => onDossier(c.id)}>Dossier</Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      ) : (
        <p className="text-sm text-lo">Loading…</p>
      )}
      <WhyDrawer id={why} onClose={() => setWhy(null)} />
      <ExperimentDrawer reference={experimentOpen ? `campaign:${id}` : null} onClose={() => setExperimentOpen(false)} />
    </Dialog>
  );
}

/**
 * A rejected candidate's story: the gates it passed and the one that stopped it, the repairs the
 * campaign tried and how each did, and the next repair worth trying — one click to simulate it.
 */
function WhyDrawer({ id, onClose }: { id: string | null; onClose: () => void }) {
  const [t, setT] = useState<CandidateTimeline | null>(null);
  const [sending, setSending] = useState(false);
  useEffect(() => {
    setT(null);
    if (!id) return;
    api.candidateTimeline(id).then(setT, (e) => toast.error(errorMessage(e)));
  }, [id]);
  async function simulateNext() {
    if (!t?.next) return;
    setSending(true);
    try {
      const q = await api.simQueue([{ expression: t.next.expression, settings: t.next.settings, label: `repair (${t.next.action}) of ${t.candidateId}`, kind: 'REGULAR' }], false);
      const err = q.find((x) => x.error)?.error;
      if (err) toast.error(err);
      else toast.success(`Repair queued (${t.next.action}): results arrive in the Queue`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSending(false);
    }
  }
  return (
    <Drawer open={!!id} title="Why it failed" subtitle="What stopped it, what was tried since, and what to try next" onClose={onClose}>
      {!t ? (
        <p className="text-sm text-lo">Reading its trail…</p>
      ) : (
        <div className="grid min-w-0 gap-4">
          <code className="block break-all font-data text-[11px] text-hi">{t.expression}</code>
          {t.failure ? (
            <p className="text-sm text-md">
              <span className="text-lo">What failed: </span>
              {t.failure}
              {t.rejectGate ? <span className="text-lo"> (stopped at {t.rejectGate})</span> : null}
            </p>
          ) : t.rejectGate ? (
            <p className="text-sm text-md">Stopped at the {t.rejectGate} gate.</p>
          ) : null}
          {t.gates.length ? (
            <div className="grid min-w-0 gap-1">
              <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Gates</p>
              <ul className="grid min-w-0 gap-1">
                {t.gates.map((g, i) => (
                  <li key={`${g.gate}-${i}`} className="flex min-w-0 items-start gap-2 text-[11px]">
                    <Badge variant={g.passed ? 'success' : 'danger'}>{g.passed ? 'pass' : 'fail'}</Badge>
                    <span className="min-w-0 flex-1">
                      <span className="text-hi">{g.gate}</span>
                      {g.value != null ? <span className="font-data text-lo"> {g.value.toFixed(2)}{g.threshold != null ? ` / ${g.threshold}` : ''}</span> : null}
                      <span className="block text-lo">{g.detail}</span>
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
          <div className="grid min-w-0 gap-1">
            <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Repairs tried ({t.tried.length})</p>
            {t.tried.length ? (
              <ul className="grid min-w-0 gap-1">
                {t.tried.map((r) => (
                  <li key={r.candidateId} className="min-w-0 border border-border px-2 py-1.5 text-[11px]">
                    <span className="flex items-center gap-1.5">
                      <Badge variant={r.stage === 'rejected' ? 'neutral' : 'success'}>{r.stage}</Badge>
                      {r.rejectGate ? <span className="text-lo">at {r.rejectGate}</span> : null}
                    </span>
                    <code className="mt-0.5 block truncate font-data text-[10px] text-md" title={r.expression}>
                      {r.expression}
                    </code>
                    <span className="block text-lo">{r.why}</span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-[11px] text-lo">None yet.</p>
            )}
          </div>
          {t.next ? (
            <div className="grid min-w-0 gap-2 border border-accent/40 bg-accent/5 p-3">
              <p className="text-[11px] text-md">
                <span className="font-semibold text-hi">Next: {t.next.action}.</span> {t.next.why}
              </p>
              <code className="block break-all font-data text-[11px] text-hi">{t.next.expression}</code>
              <p className="text-[10px] text-lo">
                {t.next.settings.region} · D{t.next.settings.delay} · {t.next.settings.universe} · {t.next.settings.neutralization} · truncation {t.next.settings.truncation}
              </p>
              <div>
                <Button size="sm" variant="accent" loading={sending} onClick={() => void simulateNext()}>
                  <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate this repair
                </Button>
              </div>
            </div>
          ) : (
            <p className="text-[11px] text-lo">{t.noNext ?? 'No further repair to try.'}</p>
          )}
        </div>
      )}
    </Drawer>
  );
}

/** A candidate's dossier (Markdown, shown as written). */
export function DossierDialog({ id, onClose }: { id: string; onClose: () => void }) {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    api.candidateDossier(id).then(setText).catch((e) => setText(`Could not load the dossier: ${errorMessage(e)}`));
  }, [id]);
  return (
    <Dialog title="Dossier" onClose={onClose} wide>
      <pre className="max-h-[65vh] overflow-y-auto whitespace-pre-wrap font-data text-xs leading-relaxed text-md">{text ?? 'Loading…'}</pre>
      <div className="mt-4 flex justify-end gap-2">
        <Button variant="outline" disabled={!text} onClick={() => text && navigator.clipboard?.writeText(text).then(() => toast.success('Copied'))}>Copy Markdown</Button>
      </div>
    </Dialog>
  );
}
