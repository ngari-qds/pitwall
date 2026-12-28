/** Day, Night, following the system (the default), and named palettes. */
export type ThemeChoice = 'system' | 'day' | 'night' | 'carbon' | 'slate' | 'paddock' | 'monaco' | 'ember' | 'dune' | 'glacier' | 'graphite' | 'mist' | 'iris' | 'linen';

/** Every theme: its name, whether it is dark, and colours for its swatch (page, surface, accent, text). */
export const THEMES: { id: ThemeChoice; label: string; dark: boolean | null; swatch: [string, string, string, string]; hint: string }[] = [
  { id: 'system', label: 'Follow system', dark: null, swatch: ['#FFFFFF', '#07111F', '#1E9AFF', '#111820'], hint: 'Day or Night, as your OS is set' },
  { id: 'day', label: 'Day', dark: false, swatch: ['#FFFFFF', '#F4F6F8', '#1E9AFF', '#111820'], hint: 'The standard light theme' },
  { id: 'night', label: 'Night', dark: true, swatch: ['#07111F', '#111E30', '#1E9AFF', '#E9EEF4'], hint: 'The standard dark theme' },
  { id: 'graphite', label: 'Graphite', dark: true, swatch: ['#212121', '#303030', '#91BCAF', '#ECECEA'], hint: 'Neutral charcoal, soft text and a muted green accent' },
  { id: 'mist', label: 'Mist', dark: false, swatch: ['#F0F4F5', '#E5ECEE', '#387D77', '#203035'], hint: 'Cool diffuse light with subdued teal' },
  { id: 'iris', label: 'Iris', dark: true, swatch: ['#1C1728', '#302942', '#B39BEA', '#EEF4FC'], hint: 'Black plum with lavender highlights' },
  { id: 'linen', label: 'Linen', dark: false, swatch: ['#F7F1E2', '#EFE1C8', '#805D28', '#1E1A14'], hint: 'Warm paper with ochre accents' },
  { id: 'carbon', label: 'Carbon', dark: true, swatch: ['#050608', '#13161B', '#4DA8FF', '#ECEFF3'], hint: 'Near black, for OLED screens and late nights' },
  { id: 'slate', label: 'Slate', dark: true, swatch: ['#12171E', '#202936', '#80D4EF', '#EEF4FC'], hint: 'Cool charcoal with cyan highlights' },
  { id: 'paddock', label: 'Paddock', dark: true, swatch: ['#06140F', '#0F251C', '#2BD99B', '#E6F3EC'], hint: 'Deep green with emerald' },
  { id: 'monaco', label: 'Monaco', dark: true, swatch: ['#0A0F1E', '#151E35', '#F2B544', '#EEF1F7'], hint: 'Navy with gold' },
  { id: 'ember', label: 'Ember', dark: true, swatch: ['#140D0A', '#241A15', '#FF7A3D', '#F6EEE9'], hint: 'Warm charcoal with orange' },
  { id: 'dune', label: 'Dune', dark: false, swatch: ['#FAF6EE', '#F2ECDF', '#13A8A8', '#1E1A14'], hint: 'Warm sand with teal' },
  { id: 'glacier', label: 'Glacier', dark: false, swatch: ['#F4F7FB', '#EBF0F7', '#6B7BFF', '#0F1626'], hint: 'Cool light with indigo' },
];

const KEY = 'pitwall.theme';
const KNOWN = new Set<string>(THEMES.map((t) => t.id));

/** The saved choice. Storage can be unavailable; the default is to follow the OS. */
export function loadTheme(): ThemeChoice {
  try {
    const v = localStorage.getItem(KEY);
    return v && KNOWN.has(v) ? (v as ThemeChoice) : 'system';
  } catch {
    return 'system';
  }
}

/** Whether a theme is dark (`null`: the system decides). */
export function themeIsDark(choice: string | null): boolean | null {
  return THEMES.find((t) => t.id === choice)?.dark ?? null;
}

export function applyTheme(choice: ThemeChoice) {
  const root = document.documentElement;
  if (choice === 'system') root.removeAttribute('data-theme');
  else root.setAttribute('data-theme', choice);
  try {
    localStorage.setItem(KEY, choice);
  } catch {
    // Not persisted; the theme still applies for this run.
  }
  window.dispatchEvent(new CustomEvent('pw:theme', { detail: choice }));
}
