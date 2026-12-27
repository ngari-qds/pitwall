import { Field, Input, NativeSelect, ToggleRow } from '@pitwall/ui';
import type { LadderFieldRule, LadderSpec, OperatorChoice, PlannedCampaign } from '../../ipc';
import { DEFAULT_LADDER } from '../../lib/ladderDefaults';

const num = (v: string, fallback: number) => (Number.isFinite(Number(v)) && v !== '' ? Number(v) : fallback);

/**
 * The Operator Ladder campaign's settings. Its own module so a build that locks the Ladder
 * (PITWALL_LOCK=ladder) stubs it out of the bundle entirely — the plan editor renders it only when
 * the feature is present.
 */
export function LadderCampaignFields({
  c,
  onChange,
}: {
  c: PlannedCampaign;
  onChange: (f: (c: PlannedCampaign) => PlannedCampaign) => void;
}) {
  const lad: LadderSpec = { ...DEFAULT_LADDER, ...(c.spec.ladder ?? {}) };
  const rule: LadderFieldRule = { by: 'either', maxUsers: 0, maxAlphas: 0, minValueScore: null, ...(lad.fieldRule ?? {}) };
  const setLadder = (patch: Partial<LadderSpec>) =>
    onChange((x) => ((x.spec.ladder = { ...DEFAULT_LADDER, ...(x.spec.ladder ?? {}), ...patch }), x));
  return (
    <div className="mt-4 grid gap-4 md:grid-cols-2 xl:grid-cols-4">
      <Field label="Fields" className="md:col-span-2" hint="Rung 0 runs each through every chosen operator">
        <Input preserveDraft value={(c.spec.fields ?? []).join(', ')} onChange={(e) => onChange((x) => ((x.spec.fields = e.target.value.split(/[\s,]+/).map((f) => f.trim()).filter(Boolean)), x))} placeholder="close, fnd6_sales" />
      </Field>
      <Field label="Operators">
        <NativeSelect value={lad.operators} onChange={(e) => setLadder({ operators: e.target.value as OperatorChoice })}>
          <option value="all">Every operator</option>
          <option value="best">Your best</option>
          <option value="usual">Your usual</option>
          <option value="unused">Unused this quarter</option>
        </NativeSelect>
      </Field>
      <Field label="Grouping">
        <NativeSelect value={lad.group} onChange={(e) => setLadder({ group: e.target.value })}>
          {['subindustry', 'industry', 'sector', 'market'].map((g) => <option key={g} value={g}>{g}</option>)}
        </NativeSelect>
      </Field>
      <Field label="Windows (days)" hint="Empty: one that suits each input's cadence">
        <Input preserveDraft value={lad.windows.join(', ')} onChange={(e) => setLadder({ windows: e.target.value.split(/[\s,]+/).map(Number).filter((n) => Number.isInteger(n) && n > 0 && n <= 512) })} placeholder="by cadence" />
      </Field>
      <Field label="Wrap the best" hint="Of each rung, into the next">
        <Input type="number" min={1} max={10} value={lad.topK} onChange={(e) => setLadder({ topK: Math.max(1, Math.min(10, Math.round(num(e.target.value, 3)))) })} />
      </Field>
      <Field label="Rungs after the first">
        <Input type="number" min={0} max={8} value={lad.maxRungs} onChange={(e) => setLadder({ maxRungs: Math.max(0, Math.min(8, Math.round(num(e.target.value, 3)))) })} />
      </Field>
      <Field label="Target Sharpe · fitness" hint="Passes BRAIN's checks with at least these">
        <span className="flex gap-2">
          <Input type="number" step={0.05} value={lad.targetSharpe} onChange={(e) => setLadder({ targetSharpe: num(e.target.value, 1.25) })} />
          <Input type="number" step={0.05} value={lad.targetFitness} onChange={(e) => setLadder({ targetFitness: num(e.target.value, 1) })} />
        </span>
      </Field>
      <ToggleRow
        label="Then try it in other settings"
        checked={lad.sweepAfter ?? true}
        onChange={(e) => setLadder({ sweepAfter: e.target.checked })}
      />
      <ToggleRow
        label="Keep wrapping after the target"
        checked={lad.keepClimbing ?? false}
        onChange={(e) => setLadder({ keepClimbing: e.target.checked })}
      />
      <Field label="Fields it takes" hint="How crowded (BRAIN's researcher and alpha counts) and how valued (the dataset's value score)">
        <span className="flex flex-wrap items-center gap-2 text-xs">
          <NativeSelect className="w-auto" value={rule.by} onChange={(e) => setLadder({ fieldRule: { ...rule, by: e.target.value as LadderFieldRule['by'] } })} aria-label="Judge crowding by">
            <option value="either">users or alphas</option>
            <option value="users">users</option>
            <option value="alphas">alphas</option>
            <option value="both">users and alphas</option>
          </NativeSelect>
          users ≤ <Input className="w-16" type="number" min={0} value={rule.maxUsers} onChange={(e) => setLadder({ fieldRule: { ...rule, maxUsers: Math.max(0, Math.round(num(e.target.value, 0))) } })} aria-label="Most researchers" />
          alphas ≤ <Input className="w-20" type="number" min={0} value={rule.maxAlphas} onChange={(e) => setLadder({ fieldRule: { ...rule, maxAlphas: Math.max(0, Math.round(num(e.target.value, 0))) } })} aria-label="Most alphas" />
          value ≥ <Input className="w-16" type="number" step={0.1} placeholder="any" value={rule.minValueScore ?? ''} onChange={(e) => setLadder({ fieldRule: { ...rule, minValueScore: e.target.value === '' ? null : num(e.target.value, 0) } })} aria-label="Least dataset value score" />
        </span>
      </Field>
      <p className="text-[11px] text-lo lg:col-span-2">Results are ranked by absolute fitness and Sharpe: a strongly negative one counts as its negation, which is simulated before the target is called reached. Once it is, the result is tried in the campaign&apos;s sweep (or two other neutralizations and another universe), and the stop says where it is best.</p>
    </div>
  );
}
