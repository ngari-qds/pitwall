import { useSyncExternalStore } from 'react';

export interface Issue {
  id: string;
  title: string;
  detail: string;
  at: number;
  count: number;
}

let issues: Issue[] = [];
let unread = 0;
let counter = 0;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
};
const notify = () => listeners.forEach((listener) => listener());

export function safeDetail(text: string) {
  return text.replace(/\b(Bearer\s+)[\w.+/=-]{8,}/gi, '$1[redacted]')
    .replace(/((?:api[_ -]?key|password|access[_ -]?token|authorization)["']?\s*[:=]\s*["']?)[^"\s,&}]+/gi, '$1[redacted]')
    .trim().slice(0, 4000);
}

export function titleOf(detail: string) {
  if (/rate.limit|too many requests|\b(?:http(?: error)?|status(?: code)?)[:\s]+429\b/i.test(detail)) return 'The service asked Pitwall to slow down';
  if (/timed out|timeout|could not connect|network|connection refused/i.test(detail)) return 'The service did not respond';
  if (/credential|sign in|unauthori[sz]ed|\b(?:http(?: error)?|status(?: code)?)[:\s]+401\b/i.test(detail)) return 'Sign-in or credentials need attention';
  if (/quota|insufficient funds|billing/i.test(detail)) return 'The provider could not run this request';
  if (/invalid updater binary format/i.test(detail)) return 'The update package could not be opened';
  const first = detail.split(/\r?\n/, 1)[0];
  return first.length <= 110 && !/^(?:\{|\[|<)|https?:\/\//i.test(first) ? first : 'Pitwall could not finish the action';
}

export function recordIssue(value: unknown, suppliedTitle?: string) {
  const detail = safeDetail(value instanceof Error ? value.message : typeof value === 'string' ? value : 'The action returned an unexpected error.');
  const at = Date.now();
  const repeat = issues.find((item) => item.detail === detail && at - item.at < 60_000);
  const issue = {
    id: repeat?.id ?? `PW-${at.toString(36).toUpperCase()}-${(++counter).toString(36).toUpperCase()}`,
    title: suppliedTitle ? safeDetail(suppliedTitle).slice(0, 110) : titleOf(detail) || 'Pitwall could not finish the action',
    detail, at, count: (repeat?.count ?? 0) + 1,
  };
  issues = [issue, ...issues.filter((item) => item.id !== issue.id)].slice(0, 60);
  if (!repeat) unread++;
  notify();
  return issue.id;
}

export function issuesRead() {
  unread = 0;
  notify();
}

export function useIssues() {
  return useSyncExternalStore(subscribe, () => issues);
}

export function useUnreadIssues() {
  return useSyncExternalStore(subscribe, () => unread);
}
