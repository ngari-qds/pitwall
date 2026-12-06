import { describe, expect, it } from 'vitest';
import { modelCaveat } from './modelFit';

describe('modelCaveat', () => {
  it('flags small and reasoning models, not the rest', () => {
    expect(modelCaveat('nvidia/nemotron-3.5-bolt-e4b')).toContain('4B');
    expect(modelCaveat('google/gemma-3-4b-it')).toContain('too small');
    expect(modelCaveat('nvidia/nemotron-3-nano-omni-30b-a3b-reasoning')).toContain('reasoning');
    expect(modelCaveat('nvidia/nemotron-3.5-lightning-30b-a3b')).toBeNull();
    expect(modelCaveat('mistralai/mistral-large-4-1t-a52b')).toBeNull();
    expect(modelCaveat('z-ai/glm-5.3-flash')).toBeNull();
  });
});
