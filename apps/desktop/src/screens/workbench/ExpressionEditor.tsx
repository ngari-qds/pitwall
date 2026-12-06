import type { ReactNode, RefObject } from 'react';
import { Badge, Button, Card, cn } from '@pitwall/ui';
import { Wand2 } from 'lucide-react';
import type { FxReport } from '../../ipc';

/**
 * A Fast Expression editor with line numbers: its header names what is being written (a regular
 * alpha, a SuperAlpha's selection or combo), says whether it compiles, and offers Format.
 */
export function ExpressionEditor({
  title,
  hint,
  value,
  onChange,
  report,
  editorRef,
  placeholder,
  rows = 12,
  actions,
}: {
  title: string;
  hint?: ReactNode;
  value: string;
  onChange: (v: string) => void;
  report: FxReport | null;
  editorRef?: RefObject<HTMLTextAreaElement | null>;
  placeholder?: string;
  rows?: number;
  actions?: ReactNode;
}) {
  const lines = Math.max(value.split('\n').length, 1);
  const errors = report?.diagnostics.filter((d) => d.severity === 'error').length ?? 0;
  return (
    <Card flat padded={false}>
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border bg-s2 px-4 py-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{title}</span>
          {value.trim() && report ? <Badge variant={report.simulatable ? 'success' : 'danger'}>{report.simulatable ? 'compiles' : `${errors} error${errors === 1 ? '' : 's'}`}</Badge> : null}
        </div>
        <div className="flex items-center gap-2">
          {actions}
          {report?.formatted && report.formatted !== value.trim() ? (
            <Button size="sm" variant="ghost" onClick={() => onChange(report.formatted ?? value)}>
              <Wand2 className="h-4 w-4" aria-hidden="true" /> Format
            </Button>
          ) : null}
        </div>
      </div>
      {hint ? <p className="border-b border-border px-4 py-2 text-xs leading-relaxed text-md">{hint}</p> : null}
      <div className="flex">
        <div className="select-none border-r border-border bg-s2 px-3 py-3 text-right font-data text-xs leading-6 text-lo" aria-hidden="true">
          {Array.from({ length: lines }, (_, i) => (
            <div key={i}>{i + 1}</div>
          ))}
        </div>
        <textarea
          ref={editorRef}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          spellCheck={false}
          aria-label={title}
          placeholder={placeholder}
          style={{ minHeight: `${rows * 1.5 + 1.5}rem` }}
          className={cn('ah-focus-ring min-w-0 flex-1 resize-y bg-s1 px-4 py-3 font-data text-sm leading-6 text-hi outline-none placeholder:text-lo')}
        />
      </div>
    </Card>
  );
}
