export const SHARED_GRAMMAR_METHODS = [
  { id: 'cs-ts-ts', label: 'Nested time series', hint: 'Apply two time-series stages before the cross-sectional transform.' },
  { id: 'lagged-innovation', label: 'Prior-history surprise', hint: 'Scale a new observation by its earlier mean and dispersion.' },
  { id: 'pair-spread', label: 'Relative spread', hint: 'Compare two ranked fields, including a bounded relative gap when supported.' },
] as const;

export const SHARED_RESEARCH_TEMPLATES = [
  { id: 'sf-smoothed-acceleration', label: 'Smoothed trend change' },
  { id: 'sf-lagged-innovation', label: 'Prior-history surprise' },
  { id: 'xd-bounded-relative-gap', label: 'Bounded relative gap' },
] as const;
