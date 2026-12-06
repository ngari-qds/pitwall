// Assemble one cross-platform release from the per-OS build artifacts and publish it to the public
// releases repo, with the in-app updater's latest.json. Run by .github/workflows/release.yml after
// every OS has built; does all platforms in one pass so latest.json never races.
//
// Expects, in ./artifacts/<bundle-NAME>/, the installers and signed updater artifacts each OS build
// uploaded. Env: GH_TOKEN (push rights to the releases repo), RELEASES_REPO, TAG (vX.Y.Z).
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';

const repo = process.env.RELEASES_REPO || 'sigmarift/pitwall-releases';
const tag = process.env.TAG;
if (!tag) throw new Error('TAG is required (e.g. v0.2.0)');
const version = tag.replace(/^v/, '');
const notes = process.env.NOTES || `Pitwall ${version}`;

const gh = (...a) => execFileSync('gh', a, { encoding: 'utf8' }).trim();
const ghOk = (...a) => {
  try {
    execFileSync('gh', a, { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
};

// Which updater platform key each build artifact directory maps to.
const PLAT = {
  'bundle-linux': 'linux-x86_64',
  'bundle-windows': 'windows-x86_64',
  'bundle-macos-arm': 'darwin-aarch64',
  'bundle-macos-intel': 'darwin-x86_64',
};

// 1. The releases repo must exist, be public (no-auth updater downloads), and have a commit.
if (!ghOk('repo', 'view', repo)) gh('repo', 'create', repo, '--public', '-d', 'Pitwall release downloads and auto-update manifest');
try {
  if (gh('api', `repos/${repo}`, '--jq', '.private') === 'true') {
    gh('repo', 'edit', repo, '--visibility', 'public', '--accept-visibility-change-consequences');
  }
} catch {
  /* best effort */
}
if (!ghOk('api', `repos/${repo}/commits`)) {
  const readme = readFileSync('scripts/releases-README.md', 'utf8');
  const b64 = Buffer.from(readme, 'utf8').toString('base64');
  gh('api', '-X', 'PUT', `repos/${repo}/contents/README.md`, '-f', 'message=Initialize releases repo', '-f', `content=${b64}`);
}

// 2. The release.
if (!ghOk('release', 'view', tag, '--repo', repo)) {
  gh('release', 'create', tag, '--repo', repo, '--title', `Pitwall ${version}`, '--notes', notes);
}

// 3. Walk the downloaded artifacts: collect installers to upload, and the one signed updater
//    artifact per platform for latest.json.
const uploads = new Set();
const platforms = {};
const dirs = existsSync('artifacts') ? readdirSync('artifacts') : [];
for (const dir of dirs) {
  const plat = PLAT[dir];
  const full = join('artifacts', dir);
  let files;
  try {
    files = readdirSync(full);
  } catch {
    continue;
  }
  for (const f of files) {
    if (/\.(AppImage|deb|rpm|dmg|msi)$/.test(f) || /-setup\.exe$/.test(f)) uploads.add(join(full, f));
  }
  if (!plat) continue;
  const sig =
    files.find((f) => /\.AppImage\.tar\.gz\.sig$/.test(f)) ||
    files.find((f) => /\.AppImage\.sig$/.test(f)) ||
    files.find((f) => /\.app\.tar\.gz\.sig$/.test(f)) ||
    files.find((f) => /-setup\.exe\.sig$/.test(f)) ||
    files.find((f) => /\.msi\.zip\.sig$/.test(f)) ||
    files.find((f) => /\.sig$/.test(f));
  if (!sig) {
    console.log(`No signed updater artifact for ${plat} — skipping its updater entry.`);
    continue;
  }
  const artifact = sig.replace(/\.sig$/, '');
  if (!existsSync(join(full, artifact))) {
    console.log(`Updater artifact ${artifact} missing next to its signature — skipping ${plat}.`);
    continue;
  }
  uploads.add(join(full, artifact));
  platforms[plat] = {
    signature: readFileSync(join(full, sig), 'utf8').trim(),
    url: `https://github.com/${repo}/releases/download/${tag}/${artifact}`,
  };
}

if (!Object.keys(platforms).length) throw new Error('No signed updater artifacts found in any build — nothing to publish.');

// 4. latest.json (Tauri v2 updater manifest) for every platform at once.
const manifest = { version, notes, pub_date: new Date().toISOString(), platforms };
writeFileSync('latest.json', JSON.stringify(manifest, null, 2) + '\n');

// 5. Upload installers + the signed updater artifacts + the manifest (clobber, so re-runs are safe).
gh('release', 'upload', tag, '--repo', repo, '--clobber', ...uploads, 'latest.json');
console.log(`Published Pitwall ${version} to ${repo} (${tag}). Platforms: ${Object.keys(platforms).join(', ')}.`);
