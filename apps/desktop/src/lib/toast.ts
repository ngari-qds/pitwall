import { invoke, isTauri } from '@tauri-apps/api/core';
import { recordIssue, safeDetail, titleOf } from './issues';

interface Options { id?: string; duration?: number }

const sent = new Map<string, number>();
export function nativeNotice(title: string, body: string, key = body) {
  if (!isTauri()) return;
  const now = Date.now();
  if (now - (sent.get(key) ?? 0) < 15_000) return;
  if (sent.size >= 100) sent.delete(sent.keys().next().value!);
  sent.set(key, now);
  void invoke('native_notice', { title: safeDetail(title), body: safeDetail(body) }).catch(() => undefined);
}

function inform(message: string, options?: Options) {
  nativeNotice('Pitwall', message, options?.id ? `${options.id}:${message}` : undefined);
}

export default Object.assign(inform, {
  success: inform,
  loading: (_message: string, _options?: Options) => undefined,
  dismiss: (_id?: string) => undefined,
  error: (message: unknown, _options?: Options) => {
    const reference = recordIssue(message);
    const detail = safeDetail(message instanceof Error ? message.message : String(message));
    nativeNotice(titleOf(detail) || 'Pitwall could not finish the action', `Open Problems in Pitwall · ${reference}`, reference);
    return reference;
  },
});
