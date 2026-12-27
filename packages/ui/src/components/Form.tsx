import { cloneElement, forwardRef, isValidElement, useId, useMemo, useState, type InputHTMLAttributes, type ReactElement, type ReactNode, type SelectHTMLAttributes, type TextareaHTMLAttributes } from 'react';
import { Check, ChevronDown, Search, X } from 'lucide-react';
import { cn } from '../lib/cn';
import { Button } from './Button';

export const Input = forwardRef<HTMLInputElement, InputHTMLAttributes<HTMLInputElement> & { invalid?: boolean; preserveDraft?: boolean }>(
  ({ className, invalid, preserveDraft, type, value, onChange, onBlur, ...props }, ref) => {
    const [draft, setDraft] = useState<string>();
    const keepDraft = value !== undefined && (type === 'number' || preserveDraft);
    return (
      <input ref={ref} className={cn('ah ah-field', invalid && 'border-danger focus:border-danger focus:ring-danger/30', className)}
        aria-invalid={invalid || undefined} {...props} type={type} value={keepDraft ? draft ?? value : value}
        onChange={(event) => {
          if (keepDraft) setDraft(event.currentTarget.value);
          if (!event.currentTarget.validity.badInput) onChange?.(event);
        }}
        onBlur={(event) => {
          setDraft(undefined);
          onBlur?.(event);
        }}
      />
    );
  },
);
Input.displayName = 'Input';

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaHTMLAttributes<HTMLTextAreaElement> & { invalid?: boolean }>(({ className, invalid, ...props }, ref) => (
  <textarea ref={ref} className={cn('ah ah-field h-auto min-h-24 py-3 leading-relaxed', invalid && 'border-danger focus:border-danger focus:ring-danger/30', className)} aria-invalid={invalid || undefined} {...props} />
));
Textarea.displayName = 'Textarea';

/** Native select styled like the inputs (always works with forms and screen readers). */
export const NativeSelect = forwardRef<HTMLSelectElement, SelectHTMLAttributes<HTMLSelectElement> & { invalid?: boolean }>(({ className, invalid, children, ...props }, ref) => (
  <div className="ah relative min-w-0">
    <select ref={ref} className={cn('ah-field appearance-none truncate pr-10', invalid && 'border-danger', className)} aria-invalid={invalid || undefined} {...props}>
      {children}
    </select>
    <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-4 w-4 -translate-y-1/2 text-lo" aria-hidden="true" />
  </div>
));
NativeSelect.displayName = 'NativeSelect';

export const Checkbox = forwardRef<HTMLInputElement, Omit<InputHTMLAttributes<HTMLInputElement>, 'type'> & { label: ReactNode }>(({ label, className, ...props }, ref) => (
  <label className={cn('ah inline-flex min-h-11 cursor-pointer items-center gap-3 font-body text-sm text-md', className)}>
    <input ref={ref} type="checkbox" className="ah-focus-ring h-4 w-4 rounded-sm accent-accent" {...props} />
    <span>{label}</span>
  </label>
));
Checkbox.displayName = 'Checkbox';

/** Bordered row with a label and a checkbox on the right (filter panels, settings). */
export const ToggleRow = forwardRef<HTMLInputElement, Omit<InputHTMLAttributes<HTMLInputElement>, 'type'> & { label: ReactNode }>(({ label, className, ...props }, ref) => (
  <label className={cn('ah flex min-h-11 cursor-pointer items-center justify-between border border-border bg-base px-3 font-body text-sm text-md', className)}>
    <span>{label}</span>
    <input ref={ref} type="checkbox" className="ah-focus-ring h-4 w-4 accent-accent" {...props} />
  </label>
));
ToggleRow.displayName = 'ToggleRow';

/** Uppercase label above a control, with optional hint or error underneath. Wires up id/aria for you. */
export function Field({ label, hint, error, children, className }: { label: ReactNode; hint?: ReactNode; error?: ReactNode; children: ReactElement; className?: string }) {
  const id = useId();
  const describedBy = error ? `${id}-error` : hint ? `${id}-hint` : undefined;
  const control = isValidElement(children)
    ? cloneElement(children as ReactElement<Record<string, unknown>>, {
        id: (children.props as { id?: string }).id ?? id,
        'aria-describedby': describedBy,
        // Kit components take `invalid`; plain DOM elements get aria-invalid instead.
        ...(error ? (typeof children.type === 'string' ? { 'aria-invalid': true } : { invalid: true }) : {}),
      })
    : children;
  return (
    <div className={cn('ah grid min-w-0 content-start gap-2', className)}>
      <label htmlFor={(children.props as { id?: string }).id ?? id} className="font-body text-xs font-semibold uppercase tracking-wider text-md">
        {label}
      </label>
      {control}
      {error ? (
        <p id={`${id}-error`} className="text-sm text-danger-ink">
          {error}
        </p>
      ) : hint ? (
        <p id={`${id}-hint`} className="text-xs text-lo">
          {hint}
        </p>
      ) : null}
    </div>
  );
}

export interface SelectOption<T extends string = string> {
  value: T;
  label: string;
  description?: string;
}

/**
 * The site's picker: a native select on large screens, and a full-width bottom sheet with search on
 * phones (easier to hit than the OS dropdown with long lists).
 */
export function Select<T extends string = string>({
  value,
  options,
  onChange,
  className,
  disabled = false,
  label = 'Select option',
  placeholder = 'Select',
  required = false,
  searchable,
}: {
  value: T | '';
  options: SelectOption<T>[];
  onChange: (value: T) => void;
  className?: string;
  disabled?: boolean;
  label?: string;
  placeholder?: string;
  required?: boolean;
  searchable?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const selected = options.find((option) => option.value === value);
  const showSearch = searchable ?? options.length > 8;
  const filtered = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    return normalized ? options.filter((option) => `${option.label} ${option.description ?? ''}`.toLowerCase().includes(normalized)) : options;
  }, [options, query]);
  const pick = (next: T) => {
    onChange(next);
    setOpen(false);
    setQuery('');
  };

  return (
    <>
      <div className="ah relative hidden lg:block">
        <select className={cn('ah-field appearance-none pr-10', className)} value={value} onChange={(event) => onChange(event.target.value as T)} disabled={disabled} required={required} aria-label={label}>
          {!required || !value ? <option value="">{placeholder}</option> : null}
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-4 w-4 -translate-y-1/2 text-lo" aria-hidden="true" />
      </div>

      <button
        type="button"
        className={cn('ah ah-field ah-focus-ring flex items-center justify-between gap-3 text-left lg:hidden', disabled ? 'cursor-not-allowed opacity-60' : 'cursor-pointer', className)}
        onClick={() => !disabled && setOpen(true)}
        disabled={disabled}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={label}
      >
        <span className={cn('min-w-0 flex-1 truncate', selected ? 'text-hi' : 'text-lo')}>{selected?.label ?? placeholder}</span>
        <ChevronDown className="h-4 w-4 shrink-0 text-lo" aria-hidden="true" />
      </button>

      {open ? (
        <div className="ah fixed inset-0 z-[120] bg-ink/55 backdrop-blur-sm [animation:ah-fade-in_160ms_ease-out] lg:hidden" role="dialog" aria-modal="true" aria-label={label}>
          <button type="button" className="absolute inset-0 h-full w-full cursor-default" aria-label="Close picker" onClick={() => setOpen(false)} />
          <div className="absolute inset-x-0 bottom-0 max-h-[84svh] overflow-hidden border-t border-border-hi bg-base pb-[env(safe-area-inset-bottom)] shadow-[0_-24px_80px_rgba(0,0,0,0.28)] [animation:ah-sheet-in_220ms_cubic-bezier(0.25,0.1,0.25,1)]">
            <div className="flex items-center justify-between border-b border-border px-4 py-3">
              <div>
                <h2 className="font-display text-2xl font-bold uppercase text-hi">{label}</h2>
                <p className="mt-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{options.length} options</p>
              </div>
              <Button size="icon" variant="ghost" aria-label="Close picker" onClick={() => setOpen(false)}>
                <X className="h-5 w-5" aria-hidden="true" />
              </Button>
            </div>
            {showSearch ? (
              <div className="border-b border-border px-4 py-3">
                <label className="flex min-h-11 items-center gap-2 border border-border bg-s1 px-3">
                  <Search className="h-4 w-4 text-accent-ink" aria-hidden="true" />
                  <input className="min-w-0 flex-1 bg-transparent text-base text-hi outline-none placeholder:text-lo" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search options" autoFocus />
                </label>
              </div>
            ) : null}
            <div className="ah-no-scrollbar max-h-[calc(84svh-132px)] overflow-y-auto px-4 py-3">
              <div className="grid gap-2">
                {filtered.map((option) => {
                  const active = option.value === value;
                  return (
                    <button
                      key={option.value}
                      type="button"
                      className={cn('ah-focus-ring flex min-h-[56px] items-center justify-between gap-3 border px-3 text-left transition', active ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border bg-s1 text-hi hover:border-border-hi hover:bg-s2')}
                      onClick={() => pick(option.value)}
                    >
                      <span className="min-w-0">
                        <span className="block truncate font-body text-sm font-semibold uppercase tracking-wider">{option.label}</span>
                        {option.description ? <span className="mt-1 block truncate text-xs normal-case tracking-normal text-md">{option.description}</span> : null}
                      </span>
                      {active ? <Check className="h-4 w-4 shrink-0" aria-hidden="true" /> : null}
                    </button>
                  );
                })}
                {!filtered.length ? <div className="border border-border bg-s1 p-4 text-sm text-md">No matching options.</div> : null}
              </div>
            </div>
          </div>
        </div>
      ) : null}
    </>
  );
}
