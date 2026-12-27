import { useRef, useState } from 'react';
import { Button, Card } from '@pitwall/ui';
import { Download, FolderOpen, Upload } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type SettingsExported } from '../../ipc';

/** What the window remembers that is worth carrying: your choices, not in-flight work or caches. */
const SKIP = /aiwrite|token|secret|password|\.draft|^pw\.step\./i;

function windowPart(): Record<string, string> {
  const out: Record<string, string> = {};
  try {
    for (let i = 0; i < window.localStorage.length; i++) {
      const k = window.localStorage.key(i);
      if (!k || !(k.startsWith('pw.') || k.startsWith('pitwall.')) || SKIP.test(k)) continue;
      const v = window.localStorage.getItem(k);
      if (v !== null) out[k] = v;
    }
  } catch {
    // Storage unavailable: the export carries the app's settings only.
  }
  return out;
}

/**
 * Your templates, rulebook edits and settings as one file, to move to another machine or keep.
 * Never secrets: API keys and your BRAIN password stay in the OS keychain.
 */
export function BundlePanel() {
  const [busy, setBusy] = useState<'export' | 'import' | null>(null);
  const [last, setLast] = useState<SettingsExported | null>(null);
  const file = useRef<HTMLInputElement>(null);

  async function exportNow() {
    setBusy('export');
    try {
      const r = await api.settingsExport(windowPart());
      setLast(r);
      toast.success(`Exported ${r.templates} template(s) and ${r.settings} setting(s)`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function importFile(f: File) {
    setBusy('import');
    try {
      const r = await api.settingsImport(await f.text());
      let ui = 0;
      if (r.ui && typeof r.ui === 'object') {
        for (const [k, v] of Object.entries(r.ui)) {
          if (typeof v !== 'string' || !(k.startsWith('pw.') || k.startsWith('pitwall.')) || SKIP.test(k)) continue;
          try {
            window.localStorage.setItem(k, v);
            ui += 1;
          } catch {
            break;
          }
        }
      }
      const refused = r.templatesRefused.length ? `; ${r.templatesRefused.length} would not save (${r.templatesRefused[0]})` : '';
      toast.success(`Imported ${r.templatesAdded} new template(s) (${r.templatesKnown} already here), ${r.rules} rulebook edit(s), ${r.settings} setting(s), ${ui} window choice(s)${refused}. Restart Pitwall for every setting to take effect.`, { duration: 12000 });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
      if (file.current) file.current.value = '';
    }
  }

  return (
    <Card className="w-full min-w-0 p-3">
      <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Templates & settings</p>
      <p className="mt-1 text-sm text-md">
        One file with your templates, rulebook edits and settings (methods, budget, digest, concurrency, alpha tag, AI choices, what each screen remembers). API keys and your password are never in it.
      </p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" onClick={exportNow} loading={busy === 'export'} disabled={!!busy}>
          <Download className="h-3.5 w-3.5" aria-hidden="true" /> Export
        </Button>
        <Button size="sm" variant="outline" onClick={() => file.current?.click()} loading={busy === 'import'} disabled={!!busy}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" /> Import a file…
        </Button>
        <input
          ref={file}
          type="file"
          accept="application/json,.json"
          className="hidden"
          aria-label="Settings export to import"
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) void importFile(f);
          }}
        />
      </div>
      {last ? (
        <p className="mt-3 flex min-w-0 items-center gap-2 text-xs text-md">
          <span className="min-w-0 truncate font-data" title={last.path}>
            {last.path}
          </span>
          <Button size="sm" variant="ghost" onClick={() => api.revealFile(last.path).catch((e) => toast.error(errorMessage(e)))}>
            <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> Show
          </Button>
        </p>
      ) : null}
    </Card>
  );
}
