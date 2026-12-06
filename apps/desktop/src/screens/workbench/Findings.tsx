import { Button, Callout, cn } from '@pitwall/ui';
import { AlertCircle, AlertTriangle, Info } from 'lucide-react';
import type { FxDiagnostic, FxReport } from '../../ipc';

const severityIcon = { error: AlertCircle, warning: AlertTriangle, info: Info } as const;
const severityTone = { error: 'text-danger-ink', warning: 'text-gold-ink', info: 'text-accent-ink' } as const;

export function counts(report: FxReport | null) {
  const c = { error: 0, warning: 0, info: 0 };
  for (const d of report?.diagnostics ?? []) c[d.severity]++;
  return c;
}

/** Moves the cursor of an editor to a finding. */
export function jumpTo(el: HTMLTextAreaElement | null, d: FxDiagnostic) {
  if (!el) return;
  el.focus();
  el.setSelectionRange(d.start, Math.max(d.start, d.end));
}

/** The compiler's findings for one expression: click one to jump to it; a fix applies in one click. */
export function Findings({ report, error, source, onSource, editor, empty = 'No findings.' }: { report: FxReport | null; error: string | null; source: string; onSource: (v: string) => void; editor: HTMLTextAreaElement | null; empty?: string }) {
  const c = counts(report);
  function applyFix(d: FxDiagnostic) {
    if (!d.fix) return;
    onSource(source.slice(0, d.fix.start) + d.fix.replacement + source.slice(d.fix.end));
  }
  return (
    <div className="grid gap-3">
      <div className="flex gap-4 font-body text-[11px] font-semibold uppercase tracking-widest">
        <span className="text-danger-ink">{c.error} errors</span>
        <span className="text-gold-ink">{c.warning} warnings</span>
        <span className="text-accent-ink">{c.info} notes</span>
      </div>
      {error ? <Callout tone="danger" title="Check failed">{error}</Callout> : null}
      <ul className="grid gap-2">
        {report?.diagnostics.map((d, i) => {
          const Icon = severityIcon[d.severity];
          return (
            <li key={i} className="border border-border p-3">
              <button type="button" className="ah-focus-ring flex w-full items-start gap-3 text-left" onClick={() => jumpTo(editor, d)}>
                <Icon className={cn('mt-0.5 h-4 w-4 shrink-0', severityTone[d.severity])} aria-hidden="true" />
                <span className="grid min-w-0 gap-1">
                  <span className="break-words text-sm text-hi">{d.message}</span>
                  <span className="font-data text-[11px] text-lo">{d.code} · line {d.line}, col {d.column}</span>
                </span>
              </button>
              {d.help ? <p className="mt-2 pl-7 text-xs leading-relaxed text-md">{d.help}</p> : null}
              {d.fix ? (
                <div className="mt-2 pl-7">
                  <Button size="sm" variant="outline" onClick={() => applyFix(d)}>
                    {d.fix.title}
                  </Button>
                </div>
              ) : null}
            </li>
          );
        })}
        {report && report.diagnostics.length === 0 ? <li className="text-sm text-md">{empty}</li> : null}
      </ul>
    </div>
  );
}
