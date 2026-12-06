/** The Pitwall mark: timing-screen bars, the last one in fire. */
export function Logo({ className = 'h-6 w-6' }: { className?: string }) {
  return (
    <svg viewBox="0 0 32 32" className={className} aria-hidden="true">
      <rect x="4" y="6" width="14" height="4" fill="rgb(var(--twc-accent))" />
      <rect x="4" y="12" width="20" height="4" fill="rgb(var(--twc-accent))" />
      <rect x="4" y="18" width="24" height="4" fill="rgb(var(--twc-accent))" />
      <rect x="4" y="24" width="10" height="4" fill="rgb(var(--twc-fire))" />
    </svg>
  );
}

export function Wordmark() {
  return (
    <span className="flex items-center gap-2">
      <Logo />
      <span className="font-display text-xl font-extrabold uppercase tracking-wider text-white">Pitwall</span>
    </span>
  );
}
