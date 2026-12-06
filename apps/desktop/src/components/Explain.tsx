import { useEffect, useState } from 'react';
import { Badge, Button, cn } from '@pitwall/ui';
import { Bot, Lightbulb, PenLine } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type Explanation, type ExplainFinding } from '../ipc';
import { openSettings } from '../lib/intent';
import { sendToWorkbench } from '../lib/workbenchDraft';

const LEVEL: Record<ExplainFinding['level'], 'danger' | 'gold' | 'success'> = { fail: 'danger', warn: 'gold', ok: 'success' };

/** Opens an expression in the Workbench with its settings. */
function openInWorkbench(expression: string, settings: Explanation['settings']) {
  sendToWorkbench({ expression, settings: settings ?? undefined });
  window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
}

/**
 * "Why did it come out like this?" for a simulated regular alpha. The rules read BRAIN's checks
 * (each failing one in words, with what usually fixes it), Sharpe by year and the deflated Sharpe;
 * with an AI provider the Analyst adds a diagnosis citing only those numbers and up to three
 * rewrites, each checked like a simulation, to open in the Workbench.
 */
export function Explain({ alphaId, className }: { alphaId: string; className?: string }) {
  const [x, setX] = useState<Explanation | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setX(null), [alphaId]);

  async function run() {
    setBusy(true);
    try {
      const e = await api.alphaExplain(alphaId);
      setX(e);
      if (e.error && !e.crew.toLowerCase().startsWith('rules')) toast.error(`The AI Analyst could not explain this: ${e.error}`, { duration: 9000 });
    } catch (err) {
      toast.error(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  const noProvider = x?.crew.toLowerCase().startsWith('rules') ?? false;
  return (
    <section aria-label="Explain this result" className={cn('grid gap-2', className)}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">What its numbers and BRAIN&apos;s checks say, what usually fixes each, and with AI the Analyst&apos;s rewrites. No simulation.</p>
        <Button size="sm" variant="outline" onClick={run} loading={busy}>
          {!busy ? <Lightbulb className="h-3.5 w-3.5" aria-hidden="true" /> : null} {x ? 'Explain again' : 'Explain'}
        </Button>
      </div>
      {x ? (
        <div className="grid gap-2">
          {x.diagnosis ? (
            <div className="border border-accent/40 bg-accent/5 px-3 py-2">
              <p className="mb-1 flex items-center gap-1.5 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">
                <Bot className="h-3 w-3" aria-hidden="true" /> {x.crew}
              </p>
              <p className="text-xs leading-relaxed text-hi">{x.diagnosis}</p>
            </div>
          ) : null}
          {x.error ? (
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-lo">
              <span>{x.error}</span>
              {noProvider ? (
                <Button size="sm" variant="ghost" onClick={() => openSettings('ai')}>
                  Add a key
                </Button>
              ) : null}
            </div>
          ) : null}
          <ul className="grid gap-1.5" aria-label="What the numbers say">
            {x.findings.map((f, i) => (
              <li key={i} className="grid gap-0.5 border border-border px-2.5 py-1.5">
                <span className="flex flex-wrap items-center gap-2">
                  <Badge variant={LEVEL[f.level]}>{f.level === 'ok' ? 'ok' : f.level === 'fail' ? 'fails' : 'watch'}</Badge>
                  <span className="font-data text-[11px] text-lo">{f.topic}</span>
                </span>
                <span className="text-xs text-hi">{f.text}</span>
                {f.remedy ? <span className="text-[11px] text-md">{f.remedy}</span> : null}
              </li>
            ))}
          </ul>
          {x.rewrites.length ? (
            <ul className="grid gap-1.5" aria-label="Rewrites the Analyst proposed">
              {x.rewrites.map((r, i) => (
                <li key={i} className="flex min-w-0 items-start gap-2 border border-border px-2.5 py-1.5">
                  <div className="grid min-w-0 flex-1 gap-0.5">
                    <code className="break-all font-data text-[11px] text-hi">{r.expression}</code>
                    <span className="text-[11px] text-md">{r.change}</span>
                    {r.settings.decay !== x.settings?.decay || r.settings.neutralization !== x.settings?.neutralization ? (
                      <span className="font-data text-[10px] text-lo">
                        decay {String(x.settings?.decay ?? '—')} → {String(r.settings.decay)} · {x.settings?.neutralization ?? '—'} → {r.settings.neutralization}
                      </span>
                    ) : null}
                    <span className="text-[10px] text-lo">{r.why}</span>
                  </div>
                  <Button size="sm" variant="outline" onClick={() => openInWorkbench(r.expression, r.settings)} title="Open in the Workbench with these settings">
                    <PenLine className="h-3.5 w-3.5" aria-hidden="true" /> Workbench
                  </Button>
                </li>
              ))}
            </ul>
          ) : null}
          {x.dropped ? <p className="text-[10px] text-lo">{x.dropped} rewrite(s) did not pass the checks and were left out.</p> : null}
        </div>
      ) : null}
    </section>
  );
}
