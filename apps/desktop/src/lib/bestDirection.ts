import toast from 'react-hot-toast';
import { api, errorMessage, type MissionDetail } from '../ipc';
import { openMissions } from './intent';

/**
 * One click to the best next thing to research: Pitwall recommends a mission from your pyramids
 * (one a submission away first, then untouched ones, multipliers counted), your coverage gaps,
 * catalog crowding and verified lessons — then starts it at once, within each campaign's own
 * simulation budget. When the plan has nothing to run, or warns that data is missing, it is not
 * started: it opens in Mission Control for you to fix and review instead.
 */
export async function runBestDirection(): Promise<MissionDetail | null> {
  const id = 'best-direction';
  toast.loading('Choosing the best direction from your pyramids and gaps…', { id });
  try {
    const planned = await api.missionPlan('');
    const p = planned.plan;
    const blocked = !p.campaigns.length || p.warnings.some((w) => /sync|empty|no scope|does not know/i.test(w));
    if (blocked) {
      toast.error(p.warnings[0] ?? 'Nothing to run yet: the recommendation has no campaigns', { id, duration: 9000 });
      openMissions('missions');
      return planned;
    }
    const started = await api.missionStart(planned.mission.id);
    toast.success(`Started “${p.title}”: ${p.campaigns.length} campaign(s), about ${p.estimatedSims} simulations${p.rationale[0] ? ` — ${p.rationale[0]}` : ''}`, { id, duration: 10000 });
    openMissions('missions');
    return started;
  } catch (e) {
    toast.error(errorMessage(e), { id });
    return null;
  }
}
