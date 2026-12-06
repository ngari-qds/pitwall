import { clsx, type ClassValue } from 'clsx';
import { extendTailwindMerge } from 'tailwind-merge';

// Teach tailwind-merge the custom font sizes/colours so overrides passed via className win cleanly.
// Without this, "text-md" (a colour here) is mistaken for a font size and silently removes text-xs/text-sm.
const COLORS = ['void', 'base', 's1', 's2', 's3', 'border', 'border-hi', 'accent', 'accent-dim', 'accent-glow', 'fire', 'fire-dim', 'gold', 'success', 'danger', 'hi', 'md', 'lo', 'inv', 'wa', 'ink', 'chrome',
  'accent-ink', 'fire-ink', 'gold-ink', 'success-ink', 'danger-ink',
  'accent-solid', 'accent-press', 'fire-solid', 'fire-press', 'danger-solid', 'chart-1'];
const merge = extendTailwindMerge({
  extend: {
    classGroups: {
      'font-family': [{ font: ['display', 'body', 'data'] }],
      'text-color': [{ text: COLORS }],
      'bg-color': [{ bg: COLORS }],
      'border-color': [{ border: COLORS }],
      'ring-color': [{ ring: COLORS }],
      shadow: [{ shadow: ['card', 'elevated', 'accent', 'fire'] }],
    },
  },
});

export function cn(...inputs: ClassValue[]) {
  return merge(clsx(inputs));
}
