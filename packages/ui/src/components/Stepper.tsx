import { useEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowLeft, ArrowRight, Check } from 'lucide-react';
import { cn } from '../lib/cn';
import { Button } from './Button';

export interface Step {
  id: string;
  title: string;
  /** One line under the title: what this step holds now (shown for every step). */
  summary?: ReactNode;
  /** A step that cannot be opened yet (an earlier step is missing something). */
  disabled?: boolean;
  done?: boolean;
}

/** The current step, remembered between visits when `key` is set; storage failures are ignored. */
export function useStep(key: string | undefined, ids: string[]): [string, (id: string) => void] {
  const read = () => {
    try {
      const v = key ? window.localStorage.getItem(`pw.step.${key}`) : null;
      return v && ids.includes(v) ? v : ids[0];
    } catch {
      return ids[0];
    }
  };
  const [step, setStep] = useState(read);
  useEffect(() => {
    if (!key) return;
    try {
      window.localStorage.setItem(`pw.step.${key}`, step);
    } catch {
      // The flow still works; it just starts at the first step next time.
    }
  }, [key, step]);
  return [step, setStep];
}

/**
 * A flow in steps: a numbered header (any open step can be clicked, so going back is one click),
 * and only the current step's content below. Moving forward slides the new step in from the right,
 * going back from the left; with reduced motion it simply appears. With `fill` the flow takes its
 * container's height and a long step scrolls inside, never the page.
 */
export function Stepper({ steps, current, onChange, children, className, fill = false }: { steps: Step[]; current: string; onChange: (id: string) => void; children: ReactNode; className?: string; fill?: boolean }) {
  const index = Math.max(0, steps.findIndex((s) => s.id === current));
  const last = useRef(index);
  const direction = index >= last.current ? 'forward' : 'back';
  useEffect(() => {
    last.current = index;
  }, [index]);
  return (
    <div className={cn('ah grid min-w-0 gap-4', fill && 'h-full min-h-0 grid-rows-[auto_minmax(0,1fr)]', className)}>
      <ol className="pw-steps grid min-w-0 gap-1 sm:flex sm:items-stretch" aria-label="Steps">
        {steps.map((s, i) => {
          const active = i === index;
          return (
            <li key={s.id} className="flex min-w-0 flex-1 items-stretch">
              <button
                type="button"
                disabled={s.disabled && !active}
                aria-current={active ? 'step' : undefined}
                onClick={() => onChange(s.id)}
                className={cn(
                  'ah-focus-ring group flex min-w-0 flex-1 items-start gap-3 border-b-2 px-3 py-2 text-left transition-colors',
                  active ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi',
                  s.disabled && !active && 'cursor-not-allowed opacity-50',
                )}
              >
                <span
                  className={cn(
                    'mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full border font-data text-[11px]',
                    active ? 'border-accent-solid bg-accent-solid text-inv' : s.done ? 'border-success text-success-ink' : 'border-border text-lo',
                  )}
                >
                  {s.done && !active ? <Check className="h-3.5 w-3.5" aria-hidden="true" /> : i + 1}
                </span>
                <span className="grid min-w-0">
                  <span className={cn('truncate font-body text-xs font-semibold uppercase tracking-widest', active ? 'text-hi' : 'text-md')}>{s.title}</span>
                  {s.summary ? <span className="truncate text-[11px] text-lo">{s.summary}</span> : null}
                </span>
              </button>
            </li>
          );
        })}
      </ol>
      <div key={current} className={cn('min-w-0', fill && 'min-h-0 overflow-y-auto', direction === 'forward' ? 'ah-step-forward' : 'ah-step-back')}>
        {children}
      </div>
    </div>
  );
}

/** Back and Next for a step, with a short hint of what Next needs. */
export function StepNav({ onBack, onNext, nextLabel = 'Next', nextDisabled, hint, children }: { onBack?: () => void; onNext?: () => void; nextLabel?: ReactNode; nextDisabled?: boolean; hint?: ReactNode; children?: ReactNode }) {
  return (
    <div className="ah flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
      <div>
        {onBack ? (
          <Button size="sm" variant="ghost" onClick={onBack}>
            <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" /> Back
          </Button>
        ) : null}
      </div>
      <div className="flex min-w-0 flex-wrap items-center justify-end gap-2">
        {hint ? <span className="text-[11px] text-lo">{hint}</span> : null}
        {children}
        {onNext ? (
          <Button size="sm" variant="accent" onClick={onNext} disabled={nextDisabled}>
            {nextLabel} <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        ) : null}
      </div>
    </div>
  );
}
