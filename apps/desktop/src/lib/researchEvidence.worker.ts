import type { Series } from '../ipc/types';
import { evaluate, factorResiduals, shadowComparison } from './researchEvidence';

export interface EvidenceRequest {
  pair: Series[];
  factors: Series[];
  book: Series[];
  from?: number;
  to?: number;
  comparableUnits: boolean;
}

export function runEvidence({ pair, factors, book, from, to, comparableUnits }: EvidenceRequest) {
  return {
    pair: evaluate(pair, from, to, comparableUnits),
    factor: pair.length && factors.length ? factorResiduals([pair[1] ?? pair[0], ...factors], from, to) : null,
    shadow: comparableUnits && pair.length === 2 ? shadowComparison([...pair, ...book], from, to) : null,
  };
}

self.addEventListener('message', (event: MessageEvent<EvidenceRequest>) => self.postMessage(runEvidence(event.data)));
