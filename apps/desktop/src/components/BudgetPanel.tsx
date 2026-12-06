import { useEffect, useState } from 'react';
import { Button, Input } from '@pitwall/ui';
import { Wallet } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type BudgetPlan } from '../ipc';
import { useScreenActive } from '../lib/screenActive';

/** Reads today's campaign budget, refreshed while the screen is open. */
function useBudget() {
  const active = useScreenActive();
  const [plan, setPlan] = useState<BudgetPlan | null>(null);
  useEffect(() => {
    if (!active) return;
    const load = () => api.budgetPlan().then(setPlan, () => setPlan(null));
    void load();
    const id = setInterval(load, 15000);
    return () => clearInterval(id);
  }, [active]);
  return [plan, setPlan] as const;
}

/**
 * The daily simulation budget for campaigns (Settings → Simulation): what you allow campaigns to
 * spend each day, shared between the running ones by how often their recent simulations passed the
 * screen. BRAIN's own quota, and the reserve kept for your manual work, apply on top.
 */
export function BudgetPanel() {
  const [plan, setPlan] = useBudget();
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (plan) setText(plan.daily == null ? '' : String(plan.daily));
  }, [plan?.daily]); // eslint-disable-line react-hooks/exhaustive-deps
  async function save(value: string) {
    setBusy(true);
    try {
      const n = value.trim() === '' ? null : Math.max(0, Math.round(Number(value) || 0));
      setPlan(await api.budgetSetDaily(n));
      toast.success(n ? `Campaigns may use ${n} simulations a day, shared by how well each does` : 'No daily campaign budget: only BRAIN’s quota limits them');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="mt-6 grid min-w-0 max-w-lg gap-3 border-t border-border pt-5">
      <div>
        <h3 className="flex items-center gap-1.5 font-display text-sm font-bold uppercase tracking-wide text-hi">
          <Wallet className="h-4 w-4 text-accent-ink" aria-hidden="true" /> Daily campaign budget
        </h3>
        <p className="mt-0.5 text-[11px] leading-relaxed text-lo">Simulations a day your campaigns may use, shared between the running ones by how often their recent simulations passed the screen (a new one gets an even share). A campaign that used its share waits until tomorrow. Empty: no daily limit beyond BRAIN&apos;s quota.</p>
      </div>
      <div className="flex items-end gap-2">
        <Input className="h-9 w-32" type="number" min={0} placeholder="no limit" value={text} onChange={(e) => setText(e.target.value.replace(/[^0-9]/g, ''))} aria-label="Simulations a day for campaigns" />
        <Button size="sm" variant="accent" loading={busy} onClick={() => void save(text)}>
          Save
        </Button>
        {plan?.daily != null ? (
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => void save('')}>
            Remove
          </Button>
        ) : null}
      </div>
      {plan ? (
        <p className="text-[11px] text-md">
          Today: <span className="font-data text-hi">{plan.sentToday}</span>
          {plan.daily != null ? <> of <span className="font-data text-hi">{plan.daily}</span></> : null} sent by campaigns.
        </p>
      ) : null}
      {plan?.shares.length ? (
        <ul className="grid min-w-0 gap-1">
          {plan.shares.map((s) => (
            <li key={s.campaignId} className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-2 border border-border px-2.5 py-1.5 text-[11px]">
              <span className="truncate text-hi" title={s.name}>
                {s.name}
              </span>
              <span className="font-data text-lo">
                {s.sentToday}/{s.allowed} · passes {Math.round(s.rate * 100)}%
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

/** Today's campaign spend against the daily budget, when one is set (the Queue header). */
export function BudgetChip() {
  const [plan] = useBudget();
  if (!plan || plan.daily == null) return null;
  const full = plan.sentToday >= plan.daily;
  return (
    <span className={`inline-flex items-center gap-1 border px-2 py-1 font-data text-[11px] ${full ? 'border-gold/50 text-gold-ink' : 'border-border text-md'}`} title="Simulations campaigns sent today against your daily budget (Settings → Simulation)">
      <Wallet className="h-3 w-3" aria-hidden="true" /> {plan.sentToday}/{plan.daily} today
    </span>
  );
}
