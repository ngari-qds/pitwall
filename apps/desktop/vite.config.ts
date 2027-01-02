import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';

// A shared build locks features with PITWALL_LOCK (comma-separated ids; see pw_auto::features).
const locked = (process.env.PITWALL_LOCK ?? '')
  .split(',')
  .map((s) => s.trim().toLowerCase())
  .filter(Boolean);
if ((!process.env.PITWALL_CHINA_LAB_OWNER?.trim() || locked.includes('owner')) && !locked.includes('china-lab')) {
  locked.push('china-lab');
}

// Each lockable feature's screen module(s) and the named exports they must stub, so a locked
// feature's code is excluded from the bundle entirely rather than shipped and hidden.
// Each lockable feature's screen module(s), matched on the import specifier's tail, and the named
// exports the stub must provide.
const LOCKED_MODULES: Record<string, { module: string; exports: string[] }[]> = {
  'research-pilot': [
    { module: 'ResearchPilot', exports: ['ResearchPilot'] },
    { module: 'PilotAutonomy', exports: ['PilotAutonomy'] },
    { module: 'PilotBrowser', exports: ['PilotBrowser'] },
    { module: 'PilotSignedBrowser', exports: ['PilotSignedBrowser'] },
    { module: 'PilotWorkflows', exports: ['PilotWorkflows'] },
    { module: 'ResearchPilotButton', exports: ['ResearchPilotButton'] },
  ],
  'china-lab': [{ module: 'ChinaLab', exports: ['ChinaLab'] }],
  "spc-research": [{ module: "SpcResearch", exports: ["SpcResearch"] }],
  ladder: [
    { module: 'LadderBench', exports: ['LadderBench'] },
    { module: 'LadderCampaignFields', exports: ['LadderCampaignFields'] },
  ],
  // Owner tools: licence register, revocations, copies in use. Absent from public releases.
  owner: [{ module: 'OwnerPanel', exports: ['OwnerPanel'] }],
};

/** Replaces each locked screen's module with an empty component, so its source is never bundled. */
function featureLock(lockedIds: string[]): Plugin {
  const stubbed = lockedIds.flatMap((id) => LOCKED_MODULES[id] ?? []);
  const PREFIX = '\0pitwall-locked:';
  return {
    name: 'pitwall-feature-lock',
    enforce: 'pre',
    resolveId(source) {
      const bare = source.replace(/\.(t|j)sx?$/, '');
      const hit = stubbed.find((s) => bare === s.module || bare.endsWith(`/${s.module}`));
      return hit ? `${PREFIX}${hit.exports.join(',')}` : null;
    },
    load(id) {
      if (!id.startsWith(PREFIX)) return null;
      const names = id.slice(PREFIX.length).split(',').filter(Boolean);
      const body = names.map((n) => {
        if (n === 'useSpotifyEmbed') return `export function ${n}(){return () => false}`;
        return `export function ${n}(){return null}`;
      }).join('\n');
      return `${body}\nexport default function PitwallLocked(){return null}`;
    },
  };
}

// Tauri serves the built files from disk and points the dev window at this server.
export default defineConfig({
  plugins: [featureLock(locked), react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  define: {
    __PITWALL_LOCKED__: JSON.stringify(locked),
  },
  build: {
    target: 'es2022',
    sourcemap: false,
    chunkSizeWarningLimit: 1500,
  },
});
