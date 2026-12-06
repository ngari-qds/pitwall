// Browser preview of the welcome flow: whether it was finished.

import type { Api, OnboardingState } from './types';

type OnboardingApi = Pick<Api, 'onboardingState' | 'onboardingFinish'>;

export function previewOnboarding(gate: () => void): OnboardingApi {
  let done = false;
  return {
    async onboardingState(): Promise<OnboardingState> {
      gate();
      return { done };
    },
    async onboardingFinish() {
      gate();
      done = true;
    },
  };
}
