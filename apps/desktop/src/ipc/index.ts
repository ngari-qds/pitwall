import { previewApi } from './preview';
import { tauriApi } from './tauri';
import type { Api } from './types';

export * from './types';

/** True inside the desktop app; false in a plain browser (`pnpm dev`). */
export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export const api: Api = inTauri ? tauriApi : previewApi;
