import { useEffect, useRef, useState } from 'react';
import { Badge, Button, Card, DataText, Field, Input, KeyValue, Panel, SectionHeading, StepNav, Stepper, Textarea, useStep, type Step } from '@pitwall/ui';
import { LayoutTemplate } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type SimSettings, type Templatized } from '../../ipc';
import { shortHash } from '../../lib/format';
import { useRemembered } from '../../lib/useRemembered';
import { remember } from '../../lib/kept';
import { DRAFT_KEYS } from '../../lib/workbenchDraft';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { SimulateCard } from '../race/SimulateCard';
import { SetupSheetCard, takeWorkbenchSheet } from '../data/SetupSheetCard';
import { ExpressionEditor } from './ExpressionEditor';
import { Findings } from './Findings';
import { useFxCheck } from './useFxCheck';
import { useSimContext } from '../../lib/simContext';
import { AiWrite } from '../../components/AiWrite';
import { WriteAndSimulate } from '../../components/WriteAndSimulate';
import { TranslatePanel } from '../../components/TranslatePanel';
import { sendToPythonBench } from '../../lib/workbenchDraft';

export const SAMPLE = `/* Post-earnings drift: rank the recent return, neutralise by industry. */
r = ts_mean(returns, 37);
group_neutralize(group_neutralize(rank(r), industry), subindustry)`;

/** A regular alpha: one expression over your data, with the regular alpha's settings. */
export function AlphaBench({ onOpenQueue, onSavedTemplate }: { onOpenQueue?: () => void; onSavedTemplate?: (id: string) => void }) {
  const [source, setSource] = useRemembered(DRAFT_KEYS.source, SAMPLE);
  // The scope and settings you research in, shared with the other benches and remembered.
  const [settings, setSettings] = useSimContext('REGULAR');
  const { report, error } = useFxCheck(source, 'regular', settings);
  const editor = useRef<HTMLTextAreaElement>(null);

  // Another screen may have sent an expression here while this one was open.
  useEffect(() => {
    const reload = () => {
      try {
        const raw = window.localStorage.getItem(`pw.${DRAFT_KEYS.source}`);
        if (raw !== null) setSource(JSON.parse(raw) as string);
      } catch {
        // Nothing to reload.
      }
    };
    window.addEventListener('pw:workbench-draft', reload);
    return () => window.removeEventListener('pw:workbench-draft', reload);
  }, [setSource]);

  // A Setup Sheet applied from the Data screen arrives with the settings to use.
  const [pendingSheet, setPendingSheet] = useState<Record<string, unknown> | null>(() => takeWorkbenchSheet());
  useEffect(() => {
    const take = () => setPendingSheet(takeWorkbenchSheet());
    window.addEventListener('pw:workbench-sheet', take);
    return () => window.removeEventListener('pw:workbench-sheet', take);
  }, []);
  useEffect(() => {
    if (!pendingSheet || !settings) return;
    setSettings({ ...settings, ...pendingSheet } as SimSettings);
    setPendingSheet(null);
    toast.success('Setup Sheet applied to the settings');
  }, [pendingSheet, settings]);
  // Your quarter's averages (from BRAIN's own operator counts and your fetched alphas): Genius
  // rewards fewer operators and fields per alpha, so a draft is compared with your own record.
  const [genius, setGenius] = useState<{ ops: number | null; fields: number | null; quarter: string } | null>(null);
  useEffect(() => {
    api.strategyOverview().then(
      (s) => setGenius({ ops: s.genius.avgOperators, fields: s.genius.avgFields, quarter: s.genius.quarter }),
      () => setGenius(null),
    );
  }, []);
  const dataset = report?.analysis?.datasets?.[0] ?? null;
  const scope = settings ? `${settings.instrumentType}·${settings.region}·${settings.delay}·${settings.universe}` : null;
  const [step, setStep] = useStep('workbench.alpha', ['write', 'settings', 'simulate']);
  const errors = report?.diagnostics.filter((d) => d.severity === 'error').length ?? 0;
  const steps: Step[] = [
    {
      id: 'write',
      title: 'Write',
      summary: !report ? 'checking…' : report.simulatable ? `compiles · ${report.analysis?.operatorCount ?? 0} operators · ${report.analysis?.uniqueFields ?? 0} field(s)` : `${errors} error(s) to fix`,
      done: !!report?.simulatable,
    },
    { id: 'settings', title: 'Settings', summary: settingsSummary(settings), done: !!settings },
    { id: 'simulate', title: 'Simulate', summary: report?.simulatable && settings ? 'ready to send' : 'write and choose settings first' },
  ];

  return (
    <>
      {/* The form loads the account's settings even before its step is open. */}
      {step !== 'settings' ? (
        <div hidden>
          <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
        </div>
      ) : null}
      <Stepper fill steps={steps} current={step} onChange={setStep}>
        {step === 'write' ? (
          <div className="grid gap-4">
            <div className="grid gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(340px,2fr)]">
              <div className="min-w-0">
                <ExpressionEditor title="Regular alpha · Fast Expression" value={source} onChange={setSource} report={report} editorRef={editor} />
              </div>
              <aside className="grid min-w-0 content-start gap-4 [&>*]:min-w-0" aria-label="Pre-flight">
                <Card className="p-5">
                  <div className="flex items-center justify-between">
                    <SectionHeading as="h3" title="Pre-flight" className="[&_h3]:text-2xl [&_.ah-accent-rule]:mb-4" />
                    {report ? <Badge variant={report.simulatable ? 'success' : 'danger'}>{report.simulatable ? 'Ready' : 'Not simulatable'}</Badge> : null}
                  </div>
                  <div className="mt-3 max-h-56 overflow-y-auto pr-1">
                    <Findings report={report} error={error} source={source} onSource={setSource} editor={editor.current} />
                  </div>
                </Card>
                <Panel id="workbench.aiwrite" defaultOpen={false} title="Write with AI" summary="Your idea in words; the AI Engineer writes it for this scope, checked before you see it">
                  <AiWrite
                    id="alpha"
                    kind="alpha"
                    settings={settings}
                    use={(d) => {
                      setSource(d.expression);
                      toast.success('In the editor: check it, then simulate');
                    }}
                    useLabel="Edit"
                    where="the first is in the Regular alpha editor, the rest under Write with AI"
                    land={(out) => remember(DRAFT_KEYS.source, out.drafts[0].expression)}
                  />
                </Panel>
                <Panel id="workbench.writesim" defaultOpen={false} title="Write & simulate in one click" summary="A batch drafted by AI or the rules (your choice), checked, and every one that passes sent to BRAIN on these settings">
                  <WriteAndSimulate settings={settings} />
                </Panel>
                <Panel id="workbench.python" defaultOpen={false} title="As a Python alpha" summary="The same idea written as BRAIN Python, checked before it is offered">
                  <TranslatePanel expression={source} settings={settings} onUse={(code, lookback) => { sendToPythonBench(code, lookback); toast.success('In the Python bench: check it, run it locally, then simulate'); }} />
                </Panel>
                {report?.analysis ? (
                  <Panel
                    id="workbench.structure"
                    defaultOpen={false}
                    title="Structure"
                    summary={`${report.analysis.operatorCount} operators · ${report.analysis.uniqueFields} fields · ${report.analysis.powerPoolStructure ? 'Power Pool structure' : 'not Power Pool'}`}
                  >
                    <KeyValue
                      items={[
                        {
                          label: 'Operators',
                          value: `${report.analysis.operatorCount}${genius?.ops != null ? ` · your ${genius.quarter} average ${genius.ops.toFixed(1)}` : ''}`,
                          // Gold above BRAIN's Power Pool limit, or above your own average (Genius rewards fewer).
                          tone: report.analysis.operatorCount > 8 || (genius?.ops != null && report.analysis.operatorCount > genius.ops) ? 'gold' : 'hi',
                        },
                        {
                          label: 'Fields (excl. groups)',
                          value: `${report.analysis.uniqueFields}${genius?.fields != null ? ` · your average ${genius.fields.toFixed(1)}` : ''}`,
                          tone: report.analysis.uniqueFields > 3 || (genius?.fields != null && report.analysis.uniqueFields > genius.fields) ? 'gold' : 'hi',
                        },
                        { label: 'Power Pool structure', value: report.analysis.powerPoolStructure ? 'yes' : 'no', tone: report.analysis.powerPoolStructure ? 'success' : 'lo' },
                        { label: 'Datasets', value: report.analysis.datasets.join(', ') || 'unknown until catalog sync' },
                        { label: 'Longest window', value: report.analysis.maxLookback ? `${report.analysis.maxLookback} days` : '—' },
                      ]}
                    />
                    {report.analysis.fields.length ? (
                      <div className="mt-4 flex flex-wrap gap-2">
                        {report.analysis.fields.map((f) => (
                          <Badge key={f.name} variant={f.kind === 'Group' || f.kind === 'GROUP' ? 'neutral' : 'accent'}>{f.name}</Badge>
                        ))}
                      </div>
                    ) : null}
                  </Panel>
                ) : null}
                {report?.canonical ? (
                  <Panel
                    id="workbench.identity"
                    defaultOpen={false}
                    title="Identity"
                    eyebrow="Same hash = same alpha, however it is written"
                    summary={report.duplicates.length ? `${report.duplicates.length} duplicate(s) in your warehouse` : 'no duplicates'}
                  >
                    <KeyValue
                      items={[
                        { label: 'Semantic hash', value: <span title={report.canonical.hash}>{shortHash(report.canonical.hash)}</span> },
                        { label: 'Family', value: <span title={report.canonical.familyHash}>{shortHash(report.canonical.familyHash)}</span> },
                        { label: 'Duplicates', value: report.duplicates.length ? report.duplicates.join(', ') : 'none in your warehouse', tone: report.duplicates.length ? 'danger' : 'lo' },
                      ]}
                    />
                    <div className="mt-4 border border-border bg-s2 p-3">
                      <DataText size="sm" tone="md" className="whitespace-pre-wrap break-all">{report.canonical.text}</DataText>
                    </div>
                  </Panel>
                ) : null}
              </aside>
            </div>
            <StepNav onNext={() => setStep('settings')} nextLabel="Settings" hint={report && !report.simulatable ? 'You can choose settings now and fix the expression after' : undefined} />
          </div>
        ) : null}
        {step === 'settings' ? (
          <div className="grid gap-4">
            <div className={dataset && scope ? 'grid gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(340px,2fr)]' : 'grid gap-4'}>
              <Card className="min-w-0 p-5">
                <p className="mb-3 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Regular alpha settings BRAIN offers this account</p>
                <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
              </Card>
              {dataset && scope ? (
                <Card className="min-w-0 p-5">
                  <p className="mb-3 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Setup Sheet · {dataset} in {scope.replace('EQUITY·', '')}</p>
                  <div className="max-h-[52vh] overflow-y-auto pr-1">
                    <SetupSheetCard
                      key={`${dataset}|${scope}`}
                      dataset={dataset}
                      scope={scope}
                      compact
                      onApply={(s) => {
                        setSettings({ ...(settings as SimSettings), ...s } as SimSettings);
                        toast.success('Setup Sheet applied to the settings');
                      }}
                    />
                  </div>
                </Card>
              ) : null}
            </div>
            <StepNav onBack={() => setStep('write')} onNext={() => setStep('simulate')} nextDisabled={!settings} nextLabel="Simulate" />
          </div>
        ) : null}
        {step === 'simulate' ? (
          <div className="grid gap-4">
            <div className="grid gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(340px,2fr)]">
              <div className="min-w-0">
                <SimulateCard draft={{ kind: 'REGULAR', expression: source }} settings={settings} simulatable={report?.simulatable ?? false} onOpenQueue={onOpenQueue} />
              </div>
              <div className="grid min-w-0 content-start gap-4">
                <Card className="min-w-0 p-5">
                  <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">What goes to BRAIN</p>
                  <DataText size="sm" tone="hi" className="block max-h-40 overflow-y-auto whitespace-pre-wrap break-all">{source.trim()}</DataText>
                  <p className="mt-2 text-[11px] text-lo">{settingsSummary(settings)}</p>
                </Card>
                <SaveAsTemplate source={source} simulatable={report?.simulatable ?? false} onSaved={onSavedTemplate} />
              </div>
            </div>
            <StepNav onBack={() => setStep('settings')} />
          </div>
        ) : null}
      </Stepper>
    </>
  );
}

/**
 * Saves the expression as a template: its fields become {f1}/{f2}, its windows {w}/{w2} and its
 * groupings {g}, so the idea can be filled with other data in the Template Studio.
 */
function SaveAsTemplate({ source, simulatable, onSaved }: { source: string; simulatable: boolean; onSaved?: (id: string) => void }) {
  const [draft, setDraft] = useState<Templatized | null>(null);
  const [text, setText] = useState('');
  const [name, setName] = useState('');
  const [why, setWhy] = useState('');
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(false);

  async function prepare() {
    setBusy(true);
    try {
      const t = await api.templateTemplatize(source);
      setDraft(t);
      setText(t.template);
      setOpen(true);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function save() {
    if (!draft) return;
    setBusy(true);
    try {
      const a = await api.templateSave({ name, template: text, rationale: why, structure: draft.structure, categories: draft.categories });
      toast.success(`Saved “${a.name}” to your templates`);
      setOpen(false);
      setDraft(null);
      onSaved?.(a.id);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Panel
      id="workbench.alpha.template"
      open={open}
      onOpenChange={setOpen}
      defaultOpen={false}
      title="Save as template"
      eyebrow="Reuse the idea with other data"
      summary={draft ? draft.template : 'fields, windows and groupings become slots'}
      actions={
        <Button size="sm" variant="outline" loading={busy && !draft} disabled={!simulatable} onClick={prepare} title={simulatable ? undefined : 'Fix the expression first'}>
          <LayoutTemplate className="h-3.5 w-3.5" aria-hidden="true" /> Make template
        </Button>
      }
    >
      {draft ? (
        <div className="grid gap-3">
          <Field label="Template" hint="{f1} {f2} data fields · {w} {w2} windows · {g} a grouping; edit what should stay fixed">
            <Textarea className="font-data" rows={3} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
          <p className="text-xs text-lo">
            {draft.structure === 'singleField' ? 'One data field' : draft.structure === 'singleDataset' ? 'Two fields from one dataset' : 'Two fields from different datasets'} · now filled with {Object.entries(draft.bindings).map(([k, v]) => `${k}=${v}`).join(', ')}
          </p>
          <Field label="Name">
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="What the idea is" />
          </Field>
          <Field label="Why it should work" hint="Who is on the other side of the trade, and why the effect lasts">
            <Textarea rows={3} value={why} onChange={(e) => setWhy(e.target.value)} />
          </Field>
          <div>
            <Button variant="accent" loading={busy} disabled={!name.trim()} onClick={save}>Save to my templates</Button>
          </div>
        </div>
      ) : (
        <p className="text-sm text-md">“Make template” turns this expression into a template you can fill with other data, simulate in bulk, or run as a campaign.</p>
      )}
    </Panel>
  );
}
