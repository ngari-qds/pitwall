import type { Notice } from '../ipc';
import { recordIssue } from './issues';

/** Backend notices are delivered by the OS. Keep full failure details in Problems. */
export function showNotice(notice: Notice) {
  if (notice.kind === 'failed' || notice.kind === 'ai-failed') {
    recordIssue(notice.body || notice.title, notice.title);
  }
}
