/** Pitwall's Tailwind preset: every design token (AutoHub palette, ink variants, both themes) as a utility. */
const rgb = (name) => `rgb(var(--twc-${name}) / <alpha-value>)`;

module.exports = {
  theme: {
    extend: {
      colors: {
        void: rgb('void'),
        base: rgb('base'),
        s1: rgb('s1'),
        s2: rgb('s2'),
        s3: rgb('s3'),
        border: rgb('border'),
        'border-hi': rgb('border-hi'),
        accent: rgb('accent'),
        'accent-dim': rgb('accent-dim'),
        'accent-glow': 'var(--c-accent-glow)',
        fire: rgb('fire'),
        'fire-dim': rgb('fire-dim'),
        gold: rgb('gold'),
        success: rgb('success'),
        danger: rgb('danger'),
        hi: rgb('hi'),
        md: rgb('md'),
        lo: rgb('lo'),
        inv: rgb('inv'),
        wa: rgb('wa'),
        ink: rgb('ink'),
        chrome: 'var(--c-chrome)',
        // Text and icons on surfaces: AA-compliant in both themes.
        'accent-ink': rgb('accent-ink'),
        'fire-ink': rgb('fire-ink'),
        'gold-ink': rgb('gold-ink'),
        'success-ink': rgb('success-ink'),
        'danger-ink': rgb('danger-ink'),
        // Fills that carry white text.
        'chart-1': rgb('chart-1'),
        'accent-solid': rgb('accent-solid'),
        'accent-press': rgb('accent-press'),
        'fire-solid': rgb('fire-solid'),
        'fire-press': rgb('fire-press'),
        'danger-solid': rgb('danger-solid'),
      },
      fontFamily: {
        display: ['var(--font-display)'],
        body: ['var(--font-body)'],
        data: ['var(--font-data)'],
      },
      borderRadius: {
        sm: '2px',
        DEFAULT: '4px',
        md: '4px',
        lg: '6px',
        xl: '8px',
        '2xl': '8px',
      },
      boxShadow: {
        card: 'var(--shadow-card)',
        elevated: 'var(--shadow-elevated)',
        accent: 'var(--shadow-accent)',
        fire: 'var(--shadow-fire)',
      },
      backgroundImage: {
        carbon:
          'linear-gradient(135deg, rgba(255,255,255,0.035) 0 1px, transparent 1px 12px), linear-gradient(45deg, rgba(255,255,255,0.025) 0 1px, transparent 1px 12px)',
      },
    },
  },
};
