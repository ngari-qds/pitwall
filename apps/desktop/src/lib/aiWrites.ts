import toast from 'react-hot-toast';
import { api, errorMessage, type WriteRequest, type Written, type WrittenDraft } from '../ipc';

/**
 * "Write with AI" requests outlive the screen that asked: a request keeps running when you move
 * away, its result is kept (per bench) until it is placed, and the bench that uses it places it
 * when it is next open. A request still running is picked up again instead of being asked twice.
 */
export interface LastWrite {
  drafts: WrittenDraft[];
  note: string | null;
  at: number;
  /** Whether the bench has put the drafts where they are used. */
  placed: boolean;
}

export const WRITE_DONE = 'pw:aiwrite-done';
const inflight = new Map<string, Promise<Written>>();
const key = (id: string) => `pw.aiwrite.last.${id}`;

export function lastWrite(id: string): LastWrite | null {
  try {
    const raw = window.localStorage.getItem(key(id));
    return raw ? (JSON.parse(raw) as LastWrite) : null;
  } catch {
    return null;
  }
}

function save(id: string, w: LastWrite) {
  try {
    window.localStorage.setItem(key(id), JSON.stringify(w));
  } catch {
    // Kept for this session only.
  }
}

export function markPlaced(id: string) {
  const w = lastWrite(id);
  if (w && !w.placed) save(id, { ...w, placed: true });
}

/** The request still running for this bench, if any. */
export function pendingWrite(id: string): Promise<Written> | null {
  return inflight.get(id) ?? null;
}

/** The note a result carries: why nothing came, or how many drafts were left out. */
export function noteOf(out: Written): string | null {
  if (out.error) return out.error;
  return out.dropped ? `${out.dropped} of its drafts did not pass the checks and were left out.` : null;
}

/**
 * Asks the AI Engineer and keeps what comes back for `id`, whether or not the screen that asked is
 * still open; `where` names where the drafts will be found, for the message when it lands, and
 * `land` inserts them where they are used (with `remember`), open or not.
 */
export function startWrite(id: string, req: WriteRequest, where: string, land?: (out: Written) => void): Promise<Written> {
  const running = inflight.get(id);
  if (running) return running;
  const p = api
    .aiWrite(req)
    .then((out) => {
      save(id, { drafts: out.drafts, note: noteOf(out), at: Date.now(), placed: false });
      // Inserted where it is used, whether or not that screen is open.
      if (out.drafts.length) land?.(out);
      if (out.error && !out.drafts.length) toast.error(`The AI Engineer could not write this: ${out.error}`, { duration: 9000, id: `aiwrite-${id}` });
      else toast.success(`The AI Engineer wrote ${out.drafts.length} draft(s): ${where}`, { id: `aiwrite-${id}` });
      window.dispatchEvent(new CustomEvent(WRITE_DONE, { detail: id }));
      return out;
    })
    .catch((e: unknown) => {
      toast.error(errorMessage(e), { id: `aiwrite-${id}` });
      throw e;
    })
    .finally(() => inflight.delete(id));
  inflight.set(id, p);
  return p;
}
