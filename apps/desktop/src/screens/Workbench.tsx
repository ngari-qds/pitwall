import { ScreenJobs } from '../components/ScreenJobs';
import { useEffect, useState } from 'react';
import { PageHeader, Tabs } from '@pitwall/ui';
import { FileCode2, FunctionSquare, GitCompareArrows, Layers, LayoutTemplate, ListTree, MessageSquareQuote, Sparkles, Sprout } from 'lucide-react';
import { useRemembered } from '../lib/useRemembered';
import { isEnabled } from '../lib/features';
import { DRAFT_KEYS, sendToWorkbench, type WorkbenchMode } from '../lib/workbenchDraft';
import { AlphaBench } from './workbench/AlphaBench';
import { DecorrelateBench } from './workbench/DecorrelateBench';
import { InventBench } from './workbench/InventBench';
import { HarvestBench } from './workbench/HarvestBench';
import { LadderBench } from './workbench/LadderBench';
import { PythonBench } from './workbench/PythonBench';
import { SpcResearch } from './workbench/SpcResearch';
import { SpcBench } from './workbench/SpcBench';
import { SuperBench } from './workbench/SuperBench';
import { TemplateStudio } from './workbench/TemplateStudio';
import { ScreenGuide } from '../components/ScreenGuide';
import { ConcurrencyChip } from '../components/Concurrency';
import { ChinaLab } from './workbench/ChinaLab';
import { invoke } from '@tauri-apps/api/core';
import { inTauri } from '../ipc';

/**
 * Write · check · simulate · submit. Each alpha type has its own bench: a regular alpha is one
 * expression with the regular settings; a SuperAlpha is a selection and a combo expression with the
 * SuperAlpha settings. Invent drafts new expressions from your own operators (nesting, arithmetic,
 * transforms, logic and conditions) without AI. Templates are worked with directly: filled with
 * data you or Pitwall choose, simulated, or run as a campaign. What you write is kept between visits.
 */
export function Workbench({ onOpenQueue, onOpenMissions }: { onOpenQueue?: () => void; onOpenMissions?: () => void }) {
  const [mode, setMode] = useRemembered<WorkbenchMode>(DRAFT_KEYS.mode, 'alpha');
  const [spcReview, setSpcReview] = useState<{ id: string } | null>(null);
  const [studioVisited, setStudioVisited] = useState(false);
  const [chinaAccess, setChinaAccess] = useState(false);
  const [focusTemplate, setFocusTemplate] = useState<string | null>(null);
  // A locked feature's bench is absent from this build; fall back to the regular alpha if a
  // remembered mode points at one.
  const activeMode: WorkbenchMode = isEnabled(mode) && (mode !== 'china-lab' || chinaAccess) ? mode : 'alpha';
  useEffect(() => {
    if (!inTauri || !isEnabled('china-lab')) return;
    let current = true;
    void invoke<boolean>('china_lab_access').then((allowed) => { if (current) setChinaAccess(allowed); }, () => undefined);
    return () => { current = false; };
  }, []);
  const studioActive = activeMode === 'spc-research';
  useEffect(() => {
    if (studioActive) setStudioVisited(true);
  }, [studioActive]);

  // Another screen may open something here while the Workbench is showing.
  useEffect(() => {
    const reload = () => {
      try {
        const raw = window.localStorage.getItem(`pw.${DRAFT_KEYS.mode}`);
        if (raw !== null) setMode(JSON.parse(raw) as WorkbenchMode);
      } catch {
        // Keep the current bench.
      }
    };
    window.addEventListener('pw:workbench-draft', reload);
    return () => window.removeEventListener('pw:workbench-draft', reload);
  }, [setMode]);

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      {/* How many go to BRAIN at once: one setting for every bench, always at the top right. */}
      <PageHeader title="Workbench" subtitle="Write · check · simulate · submit, with each alpha type's own settings, and templates you fill with the data you want" actions={<>{activeMode !== "ladder" && activeMode !== "spc" && activeMode !== "spc-research" && activeMode !== "harvest" ? <ScreenJobs key={activeMode} screen={activeMode} /> : null}<ConcurrencyChip /></>} />
      <ScreenGuide id="workbench" needs={['access', 'catalog']} steps={['Pick a bench: write an alpha, Invent ideas, climb the Operator Ladder, fill a template, a SuperAlpha or a Python alpha', 'Set the scope and the data', 'Simulate (also in other settings if you like); follow it in the Queue']} />
      <Tabs<WorkbenchMode>
        className="shrink-0"
        value={activeMode}
        onChange={setMode}
        label="Bench"
        tabs={[
          { value: 'alpha', label: 'Regular alpha', icon: FunctionSquare },
          { value: 'invent', label: 'Invent', icon: Sparkles },
          // The Operator Ladder is absent from a build that locks it.
          ...(isEnabled('ladder') ? [{ value: 'ladder' as const, label: 'Ladder', icon: ListTree }] : []),
          { value: 'templates', label: 'Templates', icon: LayoutTemplate },
          { value: 'super', label: 'SuperAlpha', icon: Layers },
          { value: 'python', label: 'Python alpha', icon: FileCode2 },
          { value: 'decorrelate', label: 'Decorrelate', icon: GitCompareArrows },
          { value: 'harvest', label: 'Harvest', icon: Sprout },
          { value: 'spc', label: 'SPC prompts', icon: MessageSquareQuote },
          ...(isEnabled('spc-research') ? [{ value: 'spc-research' as const, label: 'SPC Research Studio', icon: Sparkles }] : []),
          ...(isEnabled('china-lab') && chinaAccess ? [{ value: 'china-lab' as const, label: 'China Factor Lab', icon: FunctionSquare }] : []),
        ]}
      />
      <div className="min-h-0 flex-1">
      {activeMode === 'super' ? <SuperBench onOpenQueue={onOpenQueue} /> : null}
      {activeMode === 'alpha' ? (
        <AlphaBench
          onOpenQueue={onOpenQueue}
          onSavedTemplate={(id) => {
            setFocusTemplate(id);
            setMode('templates');
          }}
        />
      ) : null}
      {activeMode === 'invent' ? <InventBench onOpenQueue={onOpenQueue} /> : null}
      {activeMode === 'ladder' && isEnabled('ladder') ? <LadderBench onOpenQueue={onOpenQueue} onOpenMissions={onOpenMissions} /> : null}
      {activeMode === 'python' ? <PythonBench onOpenQueue={onOpenQueue} /> : null}
      {activeMode === 'decorrelate' ? <DecorrelateBench onOpenQueue={onOpenQueue} /> : null}
      {activeMode === 'harvest' ? <HarvestBench /> : null}
      {activeMode === 'china-lab' && chinaAccess && isEnabled('china-lab') ? <ChinaLab /> : null}
      {activeMode === 'spc' ? <SpcBench onReadiness={isEnabled('spc-research') ? (id) => { setSpcReview({ id }); setMode('spc-research'); } : undefined} /> : null}
      {isEnabled('spc-research') && (studioActive || studioVisited) ? (
        <div hidden={!studioActive} className="h-full min-h-0">
          <SpcResearch openRequest={spcReview} />
        </div>
      ) : null}
      {activeMode === 'templates' ? <TemplateStudio onOpenQueue={onOpenQueue} onOpenMissions={onOpenMissions} focus={focusTemplate} onEdit={(expression) => sendToWorkbench({ expression })} /> : null}
      </div>
    </div>
  );
}
