import { describe, expect, it } from 'vitest';
import { expandTemplates } from './previewSuper';

// The same cases as the app's expansion (crates/pw-auto/src/superalpha.rs), so the preview matches.
describe('selection templates', () => {
  it('expand over every combination, and paired variables move together', () => {
    const e = expandTemplates(['own && category == "{c}" && turnover < {t}'], { c: ['VOLUME', 'ANALYST'], t: ['0.2', '0.3', '0.4'] });
    expect(e.expressions).toHaveLength(6);
    expect(e.expressions).toContain('own && category == "ANALYST" && turnover < 0.4');
    const p = expandTemplates(['own && turnover > {lo} && turnover < {hi}'], { lo: ['0.1', '0.2'], hi: ['0.3', '0.5', '0.9'] }, [['lo', 'hi']]);
    expect(p.expressions).toEqual(['own && turnover > 0.1 && turnover < 0.3', 'own && turnover > 0.2 && turnover < 0.5']);
  });

  it('drop duplicates, stop at the cap, and name a variable without values', () => {
    const e = expandTemplates(['own', 'own', 'own && color == "{c}"'], { c: ['GREEN', 'BLUE', 'RED'] }, [], 3);
    expect(e.expressions).toHaveLength(3);
    expect(e.truncated).toBe(true);
    expect(expandTemplates(['own && decay <= {d}'], {}).error).toContain('{d}');
  });
});
