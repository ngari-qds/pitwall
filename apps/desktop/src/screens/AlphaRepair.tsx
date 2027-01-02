import { ScreenJobs } from '../components/ScreenJobs';
import { useEffect, useState } from 'react';
import { Button, PageHeader } from '@pitwall/ui';
import { RepairInbox } from './alphas/RepairInbox';
import { RepairChecks } from './alphas/RepairChecks';
import { useDestination } from '../lib/useDestination';
import { sendToDecorrelate, sendToWorkbench } from '../lib/workbenchDraft';

export function AlphaRepair({ onOpenWorkbench }: { onOpenWorkbench: () => void }) {
  const [destination] = useDestination('repair');
  const [repairAlpha, setRepairAlpha] = useState<string | null>(null);
  useEffect(() => { if (destination?.alphaId) setRepairAlpha(destination.alphaId); }, [destination]);
  return <div className="flex h-full min-h-0 flex-col gap-3">
    <PageHeader title="Alpha Repair" actions={<><ScreenJobs screen="repair" /><Button size="sm" variant="outline" onClick={() => { window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'alphas' })); }}>Alpha warehouse</Button></>} />
    <div className="min-h-0 flex-1 overflow-y-auto"><RepairInbox onOpen={setRepairAlpha} /></div>
    {repairAlpha ? <RepairChecks key={repairAlpha} alphaId={repairAlpha} close={() => setRepairAlpha(null)}
      onWorkbench={onOpenWorkbench ? (expression, settings) => { sendToWorkbench({ expression, settings }); setRepairAlpha(null); onOpenWorkbench(); } : undefined}
      onFields={onOpenWorkbench ? () => { sendToDecorrelate(repairAlpha); setRepairAlpha(null); onOpenWorkbench(); } : undefined} /> : null}
  </div>;
}
