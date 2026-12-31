import { useEffect, useState } from 'react';
import { AccountDoodle, regenerateDoodle } from '../components/AccountDoodle';
import { Button, Card, KeyValue, NativeSelect, PageHeader, Tabs, ToggleRow, cn } from '@pitwall/ui';
import { Bell, BookOpenCheck, Bot, Cpu, DownloadCloud, Gauge, HardDrive, KeyRound, Monitor, Moon, Palette, Sun, Tag, type LucideIcon } from 'lucide-react';
import toast from '../lib/toast';
import { api, errorMessage, type ActiveSession, type AiUsageView, type AppInfo, type LicenseStatus, type ResearchMethod } from '../ipc';
import { useCrew } from '../components/AiNotice';
import { updatesSupported } from '../lib/updater';
import { ConcurrencyEditor } from '../components/Concurrency';
import { BudgetPanel } from '../components/BudgetPanel';
import { DigestPanel } from '../components/DigestPanel';
import { THEMES, applyTheme, loadTheme, type ThemeChoice } from '../lib/theme';
import { useRemembered } from '../lib/useRemembered';
import { DataCarePanel } from './settings/DataCarePanel';
import { BundlePanel } from './settings/BundlePanel';
import { LicensePanel, LicenseIssuePanel } from '../components/LicensePanel';
import { OwnerPanel } from '../components/OwnerPanel';
import { BackdropPicker } from '../components/BackdropPicker';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { RulebookEditor } from './settings/RulebookEditor';
import { TagPanel } from './settings/TagPanel';
import { CrewPanel } from './mission/CrewPanel';
import { ScreenGuide } from '../components/ScreenGuide';
import { UpdatePanel } from '../components/UpdatePanel';
import { Drawer } from '../components/Drawer';
import { openQueue } from '../lib/intent';
import { isEnabled } from '../lib/features';
import { researchMode, setResearchMode, type ResearchMode } from '../lib/researchMode';

type Section = 'appearance' | 'notifications' | 'session' | 'simulation' | 'ai' | 'methods' | 'tag' | 'rulebook' | 'installation' | 'updates';

// In the order you set Pitwall up: the account, how much may run at once, the AI crew, then the rest.
const SECTIONS: { id: Section; label: string; hint: string; icon: LucideIcon }[] = [
  { id: 'session', label: 'Session', hint: 'account, keychain, sign out', icon: KeyRound },
  { id: 'simulation', label: 'Simulation', hint: 'at once, SuperAlphas, campaigns', icon: Gauge },
  { id: 'ai', label: 'AI & crew', hint: 'providers and keys, roles, charters', icon: Bot },
  { id: 'methods', label: 'Methods', hint: 'the research kernel, every method', icon: Cpu },
  { id: 'tag', label: 'Alpha tag', hint: 'pitwall_… on every simulation', icon: Tag },
  { id: 'rulebook', label: 'Rulebook', hint: 'thresholds, priors, region rules', icon: BookOpenCheck },
  { id: 'notifications', label: 'Notifications', hint: 'when work needs you or finishes', icon: Bell },
  { id: 'installation', label: 'Data & backups', hint: 'data folder, backups, restore, export settings', icon: HardDrive },
  { id: 'updates', label: 'Updates', hint: 'your version, one-click update', icon: DownloadCloud },
  { id: 'appearance', label: 'Appearance', hint: 'Day, Night, the system’s, or a palette', icon: Palette },
];

export function Settings({ session }: { session: ActiveSession }) {
  const [theme, setTheme] = useState<ThemeChoice>(loadTheme);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [osNotices, setOsNotices] = useState<boolean | null>(null);

  useEffect(() => {
    api.appInfo().then(setInfo);
    api.notificationsGet().then(setOsNotices).catch(() => setOsNotices(null));
  }, []);

  // A theme chosen elsewhere (the command palette) shows here too.
  useEffect(() => {
    const on = (e: Event) => setTheme((e as CustomEvent<ThemeChoice>).detail);
    window.addEventListener('pw:theme', on);
    return () => window.removeEventListener('pw:theme', on);
  }, []);

  function choose(t: ThemeChoice) {
    setTheme(t);
    applyTheme(t);
  }

  async function signOut(forget: boolean) {
    setBusy(true);
    try {
      await api.signOut(forget);
    } finally {
      setBusy(false);
    }
  }

  const [section, setSection] = useRemembered<Section>('settings.section', 'session');
  const [manage, setManage] = useState(false);
  const [licenceTab, setLicenceTab] = useState<'register' | 'issue' | 'copies'>('register');
  const [showUsage, setShowUsage] = useState(false);
  // Opened at a section from elsewhere (the command palette, the welcome flow).
  useEffect(() => {
    const go = (e: Event) => setSection((e as CustomEvent<Section>).detail);
    window.addEventListener('pw:settings-section', go);
    return () => window.removeEventListener('pw:settings-section', go);
  }, [setSection]);
  const heading = (title: string, eyebrow?: string) => (
    <div className="mb-4">
      <h2 className="font-display text-2xl font-bold uppercase tracking-wide text-hi">{title}</h2>
      {eyebrow ? <p className="mt-0.5 font-body text-[11px] uppercase tracking-widest text-lo">{eyebrow}</p> : null}
    </div>
  );

  // One section at a time, chosen from the list: nothing to scroll past.
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader title="Settings" subtitle="Session · simulation · AI and the crew · the alpha tag · the rulebook · notifications · your data and its backups · appearance" />
      <ScreenGuide id="settings" steps={['Session and Simulation first (how many run at once)', 'An AI provider if you want the crew (optional)', 'The rest when you need it']} />
      <Tabs<Section> label="Settings sections" value={section} onChange={(value) => { setSection(value); setManage(false); }}
        tabs={SECTIONS.map(({ id, label, icon }) => ({ value: id, label, icon }))} />
      <div key={section} className="min-h-0 flex-1 overflow-y-auto p-0.5">
          <ErrorBoundary name={SECTIONS.find((x) => x.id === section)?.label ?? 'This section'}>
          {section === 'appearance' ? (
            <>
              {heading('Appearance', 'Each theme has its own colours, charts included; following the system stays the default')}
              <div className="grid items-start gap-2 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]"><Card flat className="p-3"><div className="grid gap-2 sm:grid-cols-2 2xl:grid-cols-3" role="radiogroup" aria-label="Theme">
                {THEMES.map((t) => {
                  const Icon = t.id === 'system' ? Monitor : t.dark ? Moon : Sun;
                  return (
                    <button
                      key={t.id}
                      type="button"
                      role="radio"
                      aria-checked={theme === t.id}
                      onClick={() => choose(t.id)}
                      className={cn('ah-focus-ring grid gap-2 border p-3 text-left transition-colors', theme === t.id ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
                    >
                      <span className="flex h-12 overflow-hidden border border-border" aria-hidden="true">
                        {t.id === 'system' ? (
                          <>
                            <span className="flex flex-1 items-end gap-1 p-1.5" style={{ background: '#FFFFFF' }}><span className="h-2 w-6" style={{ background: '#1E9AFF' }} /><span className="h-1 w-8" style={{ background: '#111820' }} /></span>
                            <span className="flex flex-1 items-end gap-1 p-1.5" style={{ background: '#07111F' }}><span className="h-2 w-6" style={{ background: '#1E9AFF' }} /><span className="h-1 w-8" style={{ background: '#E9EEF4' }} /></span>
                          </>
                        ) : (
                          <span className="flex flex-1 items-end gap-1.5 p-1.5" style={{ background: t.swatch[0] }}>
                            <span className="h-full w-1/3" style={{ background: t.swatch[1] }} />
                            <span className="flex flex-1 flex-col justify-end gap-1">
                              <span className="h-2 w-10" style={{ background: t.swatch[2] }} />
                              <span className="h-1 w-14" style={{ background: t.swatch[3] }} />
                            </span>
                          </span>
                        )}
                      </span>
                      <span className="flex items-center gap-1.5 text-sm font-semibold text-hi">
                        <Icon className="h-3.5 w-3.5 text-lo" aria-hidden="true" /> {t.label}
                      </span>
                      <span className="text-[11px] text-lo">{t.hint}</span>
                    </button>
                  );
                })}
              </div></Card>
              <Card flat className="p-3">
                <h3 className="font-display text-lg font-bold uppercase tracking-wide text-hi">Background</h3>
                <p className="mt-0.5 text-[11px] text-lo">Behind every page and the sign-in card, in the colours of the theme above</p>
                <BackdropPicker />
                <div className="mt-3 flex items-center justify-between gap-2 border-t border-border pt-3">
                  <div className="flex items-center gap-2 text-sm"><AccountDoodle account={session.userId} />Account doodle</div>
                  <Button size="sm" variant="outline" onClick={() => regenerateDoodle(session.userId)}>Regenerate</Button>
                </div>
              </Card></div>
            </>
          ) : null}
          {section === 'notifications' ? (
            <>
              {heading('Notifications', 'When background work needs you or finishes')}
              <div className="grid items-start gap-2 xl:grid-cols-2">
                <Card flat className="grid gap-2 p-3">
                  <h3 className="text-sm font-semibold text-hi">Desktop alerts</h3>
                  <ToggleRow label="Show OS notifications" checked={osNotices ?? true} disabled={osNotices === null} onChange={(e) => api.notificationsSet(e.target.checked).then(setOsNotices)} />
                  <p className="text-xs text-lo">Potential alpha alerts include Sharpe and fitness for trusted results.</p>
                  <Button className="justify-self-start" size="sm" variant="outline" onClick={() => setSection('simulation')}>Edit Sharpe threshold</Button>
                </Card>
                <Card flat className="p-3"><DigestPanel /></Card>
              </div>
            </>
          ) : null}
          {section === 'session' ? (
            <>
              {heading('Session', 'Secrets live in the OS keychain, never in files')}
              <div className="grid items-start gap-2 xl:grid-cols-2">
                <Card flat className="grid gap-3 p-3">
                  <h3 className="text-sm font-semibold text-hi">Account</h3>
                  <KeyValue items={[
                    { label: 'Account', value: session.email },
                    { label: 'BRAIN user', value: session.userId },
                    { label: 'Renewal', value: session.renewable ? 'Automatic' : 'Manual' },
                  ]} />
                  <div className="flex flex-wrap gap-2">
                    <Button size="sm" variant="outline" loading={busy} onClick={() => signOut(false)}>Sign out</Button>
                    <Button size="sm" variant="danger" loading={busy} onClick={() => signOut(true)}>Sign out and forget account</Button>
                  </div>
                </Card>
                <div className="grid min-w-0 gap-2">
                  <ReadinessPanel session={session} onGo={setSection} />
                  <Card flat className="grid gap-2 p-3"><LicensePanel />
                    {isEnabled('owner') ? <Button size="sm" className="justify-self-start" variant="outline" onClick={() => setManage(true)}>Manage users and licences</Button> : null}
                  </Card>
                </div>
              </div>
              {isEnabled('owner') ? <Drawer open={manage} title="Users and licences" onClose={() => setManage(false)}><div className="grid min-w-0 gap-2">
                <Tabs label="Licence management" value={licenceTab} onChange={setLicenceTab} tabs={[{ value: 'register', label: 'Register' }, { value: 'issue', label: 'Issue' }, { value: 'copies', label: 'Copies in use' }]} />
                {licenceTab === 'issue' ? <Card flat className="p-3"><LicenseIssuePanel /></Card> : <OwnerPanel showCopies={licenceTab === 'copies'} />}
              </div></Drawer> : null}
            </>
          ) : null}
          {section === 'simulation' ? (
            <>
              {heading('Simulation', 'One concurrency setting for everything that simulates: the Workbench, campaigns and the autopilot')}
              <div className="grid items-start gap-2 xl:grid-cols-2">
                <Card className="grid gap-2 p-3"><ConcurrencyEditor /><KeepAwake /></Card>
                <Card className="p-3"><BudgetPanel /></Card>
              </div>
            </>
          ) : null}
          {section === 'ai' ? (
            <>
              {heading('AI & crew', 'Optional: without a provider the rules plan, draft and check; with one, the Pit Crew does')}
              <Card flat className="grid min-w-0 items-center gap-2 p-2 md:grid-cols-[minmax(0,1fr)_auto]">
                <ResearchModeToggle />
                <div className="flex flex-wrap gap-1">
                  <Button size="sm" variant="outline" onClick={() => setShowUsage(true)}>Usage</Button>
                  <Button size="sm" variant="outline" onClick={() => openQueue('ai')}>AI activity</Button>
                </div>
              </Card>
              <CrewPanel />
              <Drawer open={showUsage} title="AI usage" onClose={() => setShowUsage(false)}><UsagePanel /></Drawer>
            </>
          ) : null}
          {section === 'methods' ? (
            <>
              {heading('Methods', 'The research kernel: every way Pitwall creates, reworks, judges and learns from alphas')}
              <MethodsPanel />
            </>
          ) : null}
          {section === 'tag' ? (
            <>
              {heading('Alpha tag', 'Every alpha simulated through Pitwall carries it on BRAIN')}
              <TagPanel />
            </>
          ) : null}
          {section === 'rulebook' ? (
            <>
              {heading('Rulebook', "BRAIN's thresholds, priors and region rules as data, with sources; BRAIN's own checks decide")}
              <Card flat className="p-3">
                <RulebookEditor />
              </Card>
            </>
          ) : null}
          {section === 'installation' ? (
            <>
              {heading('Data & backups', 'Your records live on this machine; back them up and restore them here')}
              <div className="grid min-w-0 gap-2"><DataCarePanel info={info} /><Card flat className="p-2"><details><summary className="cursor-pointer text-sm font-semibold text-hi">Portable bundle</summary><div className="mt-2"><BundlePanel /></div></details></Card></div>
            </>
          ) : null}
          {section === 'updates' ? (
            <>
              {heading('Updates', 'Signed release channel')}
              <div className="grid items-start gap-2 xl:grid-cols-2"><Card flat className="p-3"><UpdatePanel version={info?.version} /></Card><Card flat className="p-3"><h3 className="text-sm font-semibold text-hi">Installed build</h3><p className="mt-1 font-data text-xs text-lo">{info?.version ?? 'Loading…'}</p></Card></div>
            </>
          ) : null}
          </ErrorBoundary>
      </div>
    </div>
  );
}

const STAGE_LABEL: Record<string, string> = { generate: 'Generate — write candidates', rework: 'Rework — improve an alpha', judge: 'Judge — decide what counts', learn: 'Learn — remember what works' };
const STAGE_ORDER = ['generate', 'rework', 'judge', 'learn'];

/**
 * The research kernel laid bare: every method the system has to create, rework, judge and learn from
 * alphas, grouped by stage, each marked rules (always on) or AI (active only with a provider and
 * AI-assisted mode). Read from the backend catalogue, so new methods appear here on their own.
 */
const compact = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1_000 ? `${(n / 1_000).toFixed(1)}k` : String(n));

/**
 * The AI usage meter: calls, tokens, failures and rate-limit hits per provider and model, over the
 * last day and week — free keys run out quietly, so this says when and where.
 */
function UsagePanel() {
  const [usage, setUsage] = useState<AiUsageView | null>(null);
  const [week, setWeek] = useState(false);
  const load = () => api.aiUsage().then(setUsage, () => setUsage({ day: [], week: [] }));
  useEffect(() => {
    void load();
  }, []);
  if (!usage) return null;
  const rows = week ? usage.week : usage.day;
  const limited = usage.day.reduce((s, u) => s + u.rateLimited, 0);
  return (
    <div className="grid min-w-0 gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-display text-sm font-bold uppercase tracking-wide text-hi">Usage</h3>
        <span className="flex items-center gap-1">
          {(['day', 'week'] as const).map((w) => (
            <Button key={w} size="sm" variant={(w === 'week') === week ? 'accent' : 'ghost'} className="h-7 px-2 text-[11px]" onClick={() => setWeek(w === 'week')}>
              {w === 'day' ? 'Last 24 h' : 'Last 7 days'}
            </Button>
          ))}
          <Button size="sm" variant="ghost" className="h-7 px-2 text-[11px]" onClick={() => void load()} aria-label="Refresh usage">
            Refresh
          </Button>
        </span>
      </div>
      {limited ? (
        <p className="text-[11px] leading-relaxed text-gold-ink">
          Rate-limited {limited} time{limited === 1 ? '' : 's'} today. When a model is limited Pitwall tries the same provider&apos;s smaller models first, then your other providers; adding a second provider spreads requests further.
        </p>
      ) : null}
      {rows.length ? (
        <div className="min-w-0 overflow-hidden border border-border">
          <table className="w-full table-fixed text-left text-[11px]">
            <thead className="bg-s2 text-[10px] uppercase tracking-widest text-lo">
              <tr>
                <th className="w-[40%] px-2 py-1.5 font-semibold">Provider · model</th>
                <th className="px-2 py-1.5 text-right font-semibold">Calls</th>
                <th className="px-2 py-1.5 text-right font-semibold">Tokens in / out</th>
                <th className="px-2 py-1.5 text-right font-semibold">Failed</th>
                <th className="px-2 py-1.5 text-right font-semibold">Rate-limited</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((u) => (
                <tr key={`${u.provider}/${u.model}`} className="border-t border-border">
                  <td className="truncate px-2 py-1.5 font-data text-hi" title={`${u.provider} · ${u.model}`}>
                    {u.provider} · {u.model}
                  </td>
                  <td className="px-2 py-1.5 text-right font-data text-md">{u.calls}</td>
                  <td className="px-2 py-1.5 text-right font-data text-md">
                    {compact(u.inputTokens)} / {compact(u.outputTokens)}
                  </td>
                  <td className={cn('px-2 py-1.5 text-right font-data', u.failures ? 'text-danger-ink' : 'text-lo')}>{u.failures}</td>
                  <td className={cn('px-2 py-1.5 text-right font-data', u.rateLimited ? 'text-gold-ink' : 'text-lo')}>{u.rateLimited}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="text-xs text-lo">No AI calls {week ? 'in the last 7 days' : 'in the last 24 hours'}.</p>
      )}
    </div>
  );
}

function MethodsPanel() {
  const { ai } = useCrew();
  const [stageFilter, setStageFilter] = useState('');
  const [methodPage, setMethodPage] = useState(0);
  const [methods, setMethods] = useState<ResearchMethod[] | null>(null);
  const [off, setOff] = useState<Set<string>>(new Set());
  const [saving, setSaving] = useState<string | null>(null);
  useEffect(() => {
    api.researchMethods().then(setMethods, () => setMethods([]));
    api.methodsDisabled().then((ids) => setOff(new Set(ids)), () => setOff(new Set()));
  }, []);
  async function toggle(meth: ResearchMethod, on: boolean) {
    setSaving(meth.id);
    try {
      setOff(new Set(await api.methodSetEnabled(meth.id, on)));
      toast.success(`${meth.name} ${on ? 'on' : 'off'}${on ? '' : ': campaigns, Autopilot and Invent skip it'}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSaving(null);
    }
  }
  if (!methods) return <p className="text-sm text-lo">Reading the kernel…</p>;
  const rulesN = methods.filter((m) => m.kind === 'rules').length;
  const aiN = methods.length - rulesN;
  const found = methods.filter((m) => !stageFilter || m.stage === stageFilter);
  const pageSize = 8;
  const currentPage = Math.min(methodPage, Math.max(0, Math.ceil(found.length / pageSize) - 1));
  const pageMethods = found.slice(currentPage * pageSize, (currentPage + 1) * pageSize);
  return (
    <div className="grid gap-3">
      <Card flat className="grid gap-2 p-3">
      <p className="text-sm text-md">
        {methods.length} methods — <span className="text-hi">{rulesN}</span> deterministic (rules) and <span className="text-hi">{aiN}</span> AI. The AI methods are {ai ? <span className="text-success-ink">active now</span> : <span className="text-gold-ink">inactive (no provider, or Rules-only mode)</span>}; the global switch lives in AI &amp; crew.
      </p>
      <p className="text-[11px] leading-relaxed text-lo">
        Untick a method to keep campaigns, Autopilot and Invent from using it{off.size ? ` (${off.size} off now)` : ''}. A Generate button you click still writes what you ask for. Judging and learning methods always run — every result passes through them.
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <NativeSelect className="w-auto" aria-label="Research stage" value={stageFilter} onChange={(e) => { setStageFilter(e.target.value); setMethodPage(0); }}>
          <option value="">All stages</option>
          {STAGE_ORDER.map((stage) => <option key={stage} value={stage}>{STAGE_LABEL[stage] ?? stage}</option>)}
        </NativeSelect>
        <span className="ml-auto text-xs text-lo">{found.length ? currentPage * pageSize + 1 : 0}–{Math.min(found.length, (currentPage + 1) * pageSize)} of {found.length}</span>
        <Button size="sm" variant="ghost" disabled={!currentPage} onClick={() => setMethodPage(currentPage - 1)}>Previous</Button>
        <Button size="sm" variant="ghost" disabled={(currentPage + 1) * pageSize >= found.length} onClick={() => setMethodPage(currentPage + 1)}>Next</Button>
      </div></Card>
      <ul className="grid gap-2 md:grid-cols-2 2xl:grid-cols-3">
            {pageMethods.map((meth) => {
              const disabled = off.has(meth.id);
              const inactive = (meth.kind === 'ai' && !ai) || disabled;
              return (
                <li key={meth.id} className={cn('grid min-w-0 gap-0.5 border border-border p-2.5', inactive && 'opacity-55')}>
                  <span className="flex min-w-0 flex-wrap items-center gap-2">
                    {meth.toggleable ? (
                      <input
                        type="checkbox"
                        className="ah-focus-ring h-4 w-4 shrink-0 accent-accent"
                        checked={!disabled}
                        disabled={saving === meth.id}
                        onChange={(e) => void toggle(meth, e.target.checked)}
                        aria-label={`${meth.name}: ${disabled ? 'off' : 'on'}`}
                        title={disabled ? 'Off: campaigns, Autopilot and Invent skip it. Tick to turn on.' : 'On. Untick to keep campaigns, Autopilot and Invent from using it.'}
                      />
                    ) : (
                      <span className={cn('h-2 w-2 shrink-0 rounded-full', meth.kind === 'ai' ? (ai ? 'bg-accent' : 'bg-border') : 'bg-success')} title="Always runs" aria-hidden="true" />
                    )}
                    <span className="text-sm font-semibold text-hi">{meth.name}</span>
                    <span className={cn('border px-1.5 py-0.5 text-[9px] font-semibold uppercase tracking-widest', meth.kind === 'ai' ? 'border-accent/40 text-accent-ink' : 'border-border text-lo')}>{meth.kind === 'ai' ? 'AI' : 'rules'}</span>
                    {disabled ? <span className="text-[10px] uppercase tracking-widest text-gold-ink">off</span> : meth.kind === 'ai' && !ai ? <span className="text-[10px] uppercase tracking-widest text-lo">inactive</span> : null}
                    {!meth.toggleable ? <span className="text-[10px] uppercase tracking-widest text-lo">always on</span> : null}
                    <span className="ml-auto min-w-0 truncate text-[11px] text-lo">{STAGE_LABEL[meth.stage] ?? meth.stage} · {meth.summary}</span>
                  </span>
                  <span className="text-[11px] leading-relaxed text-md">{meth.detail}</span>
                </li>
              );
            })}
      </ul>
    </div>
  );
}

/**
 * At-a-glance status of the external services Pitwall uses — BRAIN, the AI crew, the licence and the
 * updater — so set-up gaps are obvious and one click jumps to the place to fix each.
 */
function ReadinessPanel({ session, onGo }: { session: ActiveSession; onGo: (s: Section) => void }) {
  const { crew, ai, mode } = useCrew();
  const [license, setLicense] = useState<LicenseStatus | null>(null);
  useEffect(() => {
    api.licenseStatus().then(setLicense, () => setLicense(null));
  }, []);
  type Tone = 'good' | 'warn' | 'bad';
  const rows: { label: string; tone: Tone; text: string; go?: Section }[] = [
    { label: 'BRAIN account', tone: 'good', text: `Signed in as ${session.email}` },
    ai
      ? { label: 'AI crew', tone: 'good', text: `${crew} connected` }
      : { label: 'AI crew', tone: 'warn', text: mode === 'rules' ? 'Rules-only (AI off by choice)' : 'No provider — the rules do the work', go: 'ai' },
    license == null
      ? { label: 'Licence', tone: 'warn', text: 'checking…' }
      : license.state === 'valid' || license.state === 'notRequired'
        ? { label: 'Licence', tone: 'good', text: license.state === 'notRequired' ? 'Not required by this build' : `Valid${license.name ? ` · ${license.name}` : ''}` }
        : { label: 'Licence', tone: 'bad', text: license.message ?? license.state },
    updatesSupported()
      ? { label: 'Updates', tone: 'good', text: 'In-app updates available', go: 'updates' }
      : { label: 'Updates', tone: 'warn', text: 'Browser preview — no updater' },
  ];
  const dot: Record<Tone, string> = { good: 'bg-success', warn: 'bg-gold', bad: 'bg-danger' };
  const ink: Record<Tone, string> = { good: 'text-hi', warn: 'text-gold-ink', bad: 'text-danger-ink' };
  return (
    <div className="overflow-hidden border border-border">
      <p className="border-b border-border bg-s2 px-3 py-1.5 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Readiness</p>
      <ul>
        {rows.map((r) => (
          <li key={r.label} className="flex items-center gap-3 border-b border-border/60 px-3 py-2 last:border-b-0">
            <span className={cn('h-2 w-2 shrink-0 rounded-full', dot[r.tone])} aria-hidden="true" />
            <span className="w-28 shrink-0 text-xs text-md">{r.label}</span>
            <span className={cn('min-w-0 flex-1 truncate text-xs', ink[r.tone])} title={r.text}>{r.text}</span>
            {r.go ? (
              <Button size="sm" variant="ghost" className="h-6 shrink-0 px-2 text-[11px]" onClick={() => r.go && onGo(r.go)}>
                Set up
              </Button>
            ) : null}
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * The global switch between AI-assisted and rules-only research. Off hides every AI-assisted feature
 * across the app (via `useCrew`), and the deterministic engines do everything — even with a key set.
 */
function ResearchModeToggle() {
  const [mode, setMode] = useState<ResearchMode>(researchMode);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    const update = () => setMode(researchMode());
    window.addEventListener('pw:ai-changed', update);
    return () => window.removeEventListener('pw:ai-changed', update);
  }, []);
  return (
    <div className="grid gap-1">
      <ToggleRow
        label="AI-assisted research (off = rules only, everywhere)"
        checked={mode === 'ai'}
        disabled={saving}
        onChange={(e) => {
          const m: ResearchMode = e.target.checked ? 'ai' : 'rules';
          setSaving(true);
          api.researchMode(m).then(setResearchMode).catch((err) => toast.error(errorMessage(err))).finally(() => setSaving(false));
        }}
      />
      <span className="text-[11px] leading-relaxed text-lo">
        On: where a provider is connected, the AI crew drafts and reviews across the app. Off: the rules do everything — templates, the operator grammar and mutation, the recommender and rule-based checks — and every AI-assisted button and panel is hidden app-wide, even if a key is set. This switch takes effect everywhere at once.
      </span>
    </div>
  );
}

/** Keeps the computer from sleeping while simulations and research run (overnight runs). */
function KeepAwake() {
  const [on, setOn] = useState<boolean | null>(null);
  useEffect(() => {
    api.keepAwakeGet().then(setOn).catch(() => setOn(null));
    const update = (event: Event) => setOn((event as CustomEvent<boolean>).detail);
    window.addEventListener('pw:keep-awake', update);
    return () => window.removeEventListener('pw:keep-awake', update);
  }, []);
  if (on === null) return null;
  return (
    <div className="grid gap-1 border-t border-border pt-3">
      <ToggleRow
        label="Keep this computer awake while simulations or research run"
        checked={on}
        onChange={(e) => {
          const next = e.target.checked;
          api.keepAwakeSet(next).then((on) => { setOn(on); window.dispatchEvent(new CustomEvent('pw:keep-awake', { detail: on })); }).catch((err) => toast.error(errorMessage(err)));
        }}
      />
      <span className="text-[11px] text-lo">So an overnight run is not cut short by the system going to sleep. The screen may still turn off; the computer may sleep again as soon as the work is done.</span>
    </div>
  );
}
