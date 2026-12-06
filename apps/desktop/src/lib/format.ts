const int = new Intl.NumberFormat('en-US');

export const fmtInt = (n: number) => int.format(n);

/** "3h 12m", "45m", "under a minute". */
export function fmtDuration(seconds: number): string {
  if (seconds <= 0) return 'expired';
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  if (h > 0) return `${h}h ${String(m).padStart(2, '0')}m`;
  if (m > 0) return `${m}m`;
  return 'under a minute';
}

/** "12 min ago", "3 days ago". */
export function fmtAgo(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86_400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86_400)} days ago`;
}

export const shortHash = (h: string) => (h.length > 12 ? `${h.slice(0, 12)}…` : h);
