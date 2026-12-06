#!/usr/bin/env node
// Checks a published release the way an installed app will see it, right after a publish:
//   node scripts/verify-release.mjs <owner/releases-repo> <tag> <version> <platform> <asset>
// Reads the release's latest.json and asset list through `gh` (authenticated, so never a stale CDN
// copy) and fails when anything would make an in-app update fail or point at the wrong build:
//   - latest.json's version is not <version>;
//   - <platform> is missing, or its url is not <asset> on <tag>;
//   - any platform's file is not attached to the release;
//   - any platform's signature was made for another file or another version (the updater refuses
//     those: "The update was signed for version X but the endpoint announced version Y").
// Exits 1 with every problem listed; 0 with a one-line summary per platform when all is well.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [repo, tag, version, platform, asset] = process.argv.slice(2);
if (!repo || !tag || !version || !platform || !asset) {
  console.error('usage: verify-release.mjs <owner/repo> <tag> <version> <platform> <asset>');
  process.exit(2);
}

const gh = (args) => execFileSync('gh', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
const dir = mkdtempSync(join(tmpdir(), 'pw-verify-'));
let manifest;
let assets;
try {
  gh(['release', 'download', tag, '--repo', repo, '--pattern', 'latest.json', '--dir', dir, '--clobber']);
  manifest = JSON.parse(readFileSync(join(dir, 'latest.json'), 'utf8'));
  assets = JSON.parse(gh(['release', 'view', tag, '--repo', repo, '--json', 'assets'])).assets.map((a) => a.name);
} catch (e) {
  console.error(`✗ Could not read ${tag} on ${repo}: ${String(e.stderr || e.message || e).trim()}`);
  process.exit(1);
} finally {
  rmSync(dir, { recursive: true, force: true });
}

/** What a minisign signature says it signed: { file, version } from its trusted comment. */
function signed(sig) {
  let text = '';
  try {
    text = Buffer.from(sig, 'base64').toString('utf8');
  } catch {
    return {};
  }
  const line = text.split('\n').find((l) => l.startsWith('trusted comment:')) ?? '';
  const field = (k) => (line.match(new RegExp(`${k}:([^\\t]+)`)) ?? [])[1]?.trim();
  return { file: field('file'), version: field('version') };
}

const problems = [];
const ok = [];
if (manifest.version !== version) problems.push(`latest.json says version ${manifest.version}, this publish is ${version}`);
const platforms = manifest.platforms ?? {};
if (!platforms[platform]) problems.push(`latest.json has no ${platform} entry`);
for (const [plat, entry] of Object.entries(platforms)) {
  const file = decodeURIComponent(String(entry.url ?? '').split('/').pop() ?? '');
  const onTag = String(entry.url ?? '').includes(`/releases/download/${tag}/`);
  const s = signed(String(entry.signature ?? ''));
  const why = [];
  if (!onTag) why.push(`its url is not on ${tag}: ${entry.url}`);
  if (!assets.includes(file)) why.push(`${file} is not attached to ${tag}`);
  if (s.file !== file) why.push(`its signature is for ${s.file ?? 'an unreadable file'}, not ${file}`);
  if (s.version !== manifest.version) why.push(`its signature is for version ${s.version ?? '?'}, not ${manifest.version}`);
  if (plat === platform && file !== asset) why.push(`it points at ${file}, this publish uploaded ${asset}`);
  if (why.length) problems.push(`${plat}: ${why.join('; ')}`);
  else ok.push(`${plat} → ${file} (signed for ${s.version})`);
}

if (problems.length) {
  console.error(`✗ ${tag} would not update correctly:`);
  for (const p of problems) console.error(`  - ${p}`);
  console.error('  Fix: re-run the publish script for the platform named (after git pull), or --no-build if its build is current.');
  process.exit(1);
}
console.log(`✓ Verified ${tag}: version ${version}`);
for (const line of ok) console.log(`  ${line}`);
const missing = ['linux-x86_64', 'windows-x86_64', 'darwin-aarch64', 'darwin-x86_64'].filter((p) => !platforms[p]);
if (missing.length) console.log(`  Not published yet for: ${missing.join(', ')} — installs there see "no update for this system yet".`);
