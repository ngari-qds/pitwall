import { useEffect, useRef, useState } from 'react';
import { Globe, Sparkles, X } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type Notice } from '../ipc';

/**
 * The potential-alpha notice: when a batch turns up an alpha that beats your Sharpe floor, it is not
 * shown as an ordinary toast but as a distinct, animated card that slides up and glows, bottom-right,
 * so a real find stands out from routine status. Only potential alphas come here — never "a batch
 * finished" or a failure. Reduced-motion is honoured (it simply appears).
 */

type Card = { id: number; notice: Notice };
let nextId = 1;
const listeners = new Set<(n: Notice) => void>();

/** Routed here from `showNotice` for a potential-alpha notice (kind `batch`). */
export function emitPotentialAlpha(n: Notice) {
  for (const l of listeners) l(n);
}

/** At most this many cards stack at once; older ones drop off. */
const MAX_CARDS = 3;
/** How long a card stays before it fades out (ms). */
const LINGER_MS = 14_000;

function AlphaCard({ card, onDone }: { card: Card; onDone: (id: number) => void }) {
  const [shown, setShown] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const timers = useRef<number[]>([]);
  useEffect(() => {
    // In on the next frame (so the transition runs), then schedule the exit.
    const raf = requestAnimationFrame(() => setShown(true));
    timers.current.push(
      window.setTimeout(() => setLeaving(true), LINGER_MS),
      window.setTimeout(() => onDone(card.id), LINGER_MS + 400),
    );
    return () => {
      cancelAnimationFrame(raf);
      timers.current.forEach(clearTimeout);
    };
  }, [card.id, onDone]);
  const close = () => {
    setLeaving(true);
    window.setTimeout(() => onDone(card.id), 350);
  };
  return (
    <div
      role="status"
      className={[
        'pointer-events-auto w-80 max-w-[calc(100vw-2rem)] overflow-hidden rounded-md border border-success/60 bg-s1 shadow-lg',
        'transition-all duration-300 ease-out motion-reduce:transition-none',
        shown && !leaving ? 'translate-y-0 opacity-100' : 'translate-y-3 opacity-0',
      ].join(' ')}
    >
      <div className="flex items-start gap-2 p-3">
        <span className="mt-0.5 grid h-7 w-7 shrink-0 place-items-center rounded-full bg-success/15 text-success-ink motion-safe:animate-pulse">
          <Sparkles className="h-4 w-4" aria-hidden="true" />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-sm font-semibold text-hi">{card.notice.title}</p>
          {card.notice.body ? <p className="mt-0.5 break-words text-[11px] text-md">{card.notice.body}</p> : null}
          {card.notice.alphaId ? (
            <button
              type="button"
              className="ah-focus-ring mt-1.5 inline-flex items-center gap-1 rounded border border-border px-1.5 py-0.5 text-[11px] text-hi hover:border-border-hi"
              onClick={() => api.openInBrain(card.notice.alphaId ?? '').catch((e) => toast.error(errorMessage(e)))}
            >
              <Globe className="h-3 w-3" aria-hidden="true" /> Open in BRAIN
            </button>
          ) : null}
        </div>
        <button type="button" onClick={close} aria-label="Dismiss" className="ah-focus-ring -m-1 shrink-0 rounded p-1 text-lo hover:text-hi">
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
      {/* A thin accent bar that drains over the linger, so the card's life is visible. */}
      <span className="block h-0.5 bg-success/70 motion-reduce:hidden" style={{ animation: shown && !leaving ? `potential-drain ${LINGER_MS}ms linear forwards` : 'none' }} />
      <style>{'@keyframes potential-drain { from { width: 100%; } to { width: 0%; } }'}</style>
    </div>
  );
}

/** Mounted once near the Toaster; renders the animated potential-alpha cards. */
export function PotentialAlphaStack() {
  const [cards, setCards] = useState<Card[]>([]);
  useEffect(() => {
    const on = (notice: Notice) => setCards((cs) => [...cs, { id: nextId++, notice }].slice(-MAX_CARDS));
    listeners.add(on);
    return () => void listeners.delete(on);
  }, []);
  const remove = (id: number) => setCards((cs) => cs.filter((c) => c.id !== id));
  if (!cards.length) return null;
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-[60] flex flex-col gap-2" aria-live="polite">
      {cards.map((c) => (
        <AlphaCard key={c.id} card={c} onDone={remove} />
      ))}
    </div>
  );
}
