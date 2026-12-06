import { useState } from 'react';
import { Badge, Button, Checkbox, Textarea } from '@pitwall/ui';
import { Languages } from 'lucide-react';
import { api, errorMessage, type PyTranslation, type SimSettings } from '../ipc';
import { useCrew } from './AiNotice';

/**
 * A Fast Expression written as a BRAIN Python alpha: Pitwall's rules translate the common operators;
 * the AI Engineer takes over what they cannot (or when asked), from BRAIN's five-part prompt. Every
 * translation is checked against the Python rules before it is offered.
 */
export function TranslatePanel({ expression, settings, onUse, editable = false, useLabel = 'Open in the Python bench' }: { expression?: string; settings: SimSettings | null; onUse: (code: string, lookback: number) => void; editable?: boolean; useLabel?: string }) {
  const [text, setText] = useState(expression ?? '');
  const [ai, setAi] = useState(false);
  const [busy, setBusy] = useState(false);
  const [t, setT] = useState<PyTranslation | null>(null);
  const [error, setError] = useState<string | null>(null);
  const crew = useCrew();
  const source = editable ? text : (expression ?? '');

  async function translate() {
    if (!settings || !source.trim()) return;
    setBusy(true);
    setError(null);
    try {
      setT(await api.pyTranslate(source, settings, ai && crew.ai));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const errors = t?.report?.diagnostics.filter((d) => d.severity === 'error') ?? [];
  return (
    <div className="grid gap-2">
      {editable ? <Textarea rows={2} className="font-data text-xs" value={text} onChange={(e) => setText(e.target.value)} placeholder="rank(-ts_delta(close, 5))" aria-label="Fast Expression to translate" /> : null}
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" loading={busy} disabled={!settings || !source.trim()} onClick={translate}>
          <Languages className="h-3.5 w-3.5" aria-hidden="true" /> Translate to Python
        </Button>
        <Checkbox className="min-h-0" label="Ask the AI Engineer too" checked={ai && crew.ai} disabled={!crew.ai} title={crew.ai ? 'It sends the expression to your AI provider, if your privacy mode allows it' : 'No AI provider is connected: the rules translate alone'} onChange={(e) => setAi(e.target.checked)} />
      </div>
      {error ? <p className="text-xs text-danger-ink">{error}</p> : null}
      {t ? (
        <div className="grid gap-1.5 text-xs">
          {t.code ? (
            <p className="flex flex-wrap items-center gap-2">
              <Badge variant={errors.length ? 'danger' : 'success'}>{errors.length ? `${errors.length} error(s)` : 'follows BRAIN’s rules'}</Badge>
              <span className="text-lo">by {t.by === 'rules' ? 'Pitwall’s rules' : `the AI Engineer (${t.by})`} · lookback {t.lookback} · reads {t.rules.fields.join(', ') || '—'}</span>
            </p>
          ) : (
            <p className="text-danger-ink">Not translated: the rules do not cover {t.rules.unsupported.join(', ')}.</p>
          )}
          {t.rules.notes.map((n) => <p key={n} className="text-gold-ink">{n}</p>)}
          {t.aiNotes ? <p className="text-md">Engineer: {t.aiNotes}</p> : null}
          {t.aiError ? <p className="text-lo">{t.aiError}</p> : null}
          {t.code ? (
            <div>
              <Button size="sm" variant="accent" onClick={() => t.code && onUse(t.code, Math.max(1, t.lookback))}>
                {useLabel}
              </Button>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
