import { useEffect, useState } from 'react';

const seedKey = (account: string) => `pw.avatar.${account}`;
const randomSeed = () => crypto.getRandomValues(new Uint32Array(1))[0];

function seedFor(account: string) {
  const key = seedKey(account);
  try {
    const stored = localStorage.getItem(key);
    if (stored !== null && /^\d+$/.test(stored)) return Number(stored);
    const seed = randomSeed();
    localStorage.setItem(key, String(seed));
    return seed;
  } catch { return 0; }
}

export function regenerateDoodle(account: string) {
  try {
    localStorage.setItem(seedKey(account), String(randomSeed()));
    window.dispatchEvent(new CustomEvent('pw:avatar', { detail: account }));
  } catch { /* The current avatar remains usable if storage is unavailable. */ }
}

export function AccountDoodle({ account, className }: { account: string; className?: string }) {
  const [state, setState] = useState(() => ({ account, seed: seedFor(account) }));
  useEffect(() => {
    function refresh() { setState({ account, seed: seedFor(account) }); }
    function receive(e: Event) { if ((e as CustomEvent).detail === account) refresh(); }
    refresh();
    window.addEventListener('pw:avatar', receive);
    return () => window.removeEventListener('pw:avatar', receive);
  }, [account]);
  const seed = state.account === account ? state.seed : seedFor(account);
  const points = Array.from({ length: 6 }, (_, i) => {
    const angle = (i / 6) * Math.PI * 2;
    const radius = 4 + ((seed >>> (i * 4)) & 7) * 0.7;
    return `${12 + Math.cos(angle) * radius},${12 + Math.sin(angle) * radius}`;
  });
  const palette = ['text-accent-ink', 'text-success-ink', 'text-gold-ink', 'text-md'];
  return <svg viewBox="0 0 24 24" className={`${className ?? 'h-5 w-5'} ${palette[(seed >>> 26) % palette.length]}`} aria-hidden="true">
    <polygon points={points.join(' ')} stroke="currentColor" fill="none" strokeWidth="2" strokeLinejoin="round" />
    <polyline points={`${points[(seed >>> 17) % 6]} 12,12 ${points[(seed >>> 23) % 6]}`} stroke="currentColor" fill="none" strokeWidth="1.5" />
    <circle cx="12" cy="12" r="1.75" fill="currentColor" />
  </svg>;
}
