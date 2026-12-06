import { Checkbox, cn } from '@pitwall/ui';
import { BACKDROPS, applyBackdrop, setBackdropStill, useBackdrop } from '../lib/backdrop';
import { Backdrop } from './Backdrop';

/** Settings → Appearance: the page background, each shown as it looks in the current theme. */
export function BackdropPicker() {
  const b = useBackdrop();
  return (
    <>
      <div className="mt-3 grid gap-3 sm:grid-cols-3 xl:grid-cols-5" role="radiogroup" aria-label="Background">
        {BACKDROPS.map((x) => (
          <button
            key={x.id}
            type="button"
            role="radio"
            aria-checked={b.choice === x.id}
            onClick={() => applyBackdrop(x.id)}
            className={cn('ah-focus-ring grid gap-2 border p-2.5 text-left transition-colors', b.choice === x.id ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
          >
            <span className="relative block h-16 overflow-hidden border border-border bg-base" aria-hidden="true">
              {/* Twice over: at this size the real thing is too faint to judge. */}
              <Backdrop choice={x.id} still />
              <Backdrop choice={x.id} still />
              <span className="absolute left-2 top-2 h-1.5 w-10 bg-hi/70" />
              <span className="absolute left-2 top-5 h-6 w-16 border border-border bg-s1" />
            </span>
            <span className="text-sm font-semibold text-hi">{x.label}</span>
            <span className="text-[11px] leading-snug text-lo">{x.hint}</span>
          </button>
        ))}
      </div>
      <Checkbox
        className="mt-4"
        label="Keep it still (it always is when your system asks for less motion)"
        checked={b.still}
        onChange={(e) => setBackdropStill(e.target.checked)}
      />
    </>
  );
}
