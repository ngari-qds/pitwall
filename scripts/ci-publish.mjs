
// Assemble one cross-platform release from the per-OS build artifacts and publish to the public
// releases repo, with the in-app updater's latest.json.
//
// Run after the main builds settle, then again if the optional ARM bundle arrives.
//
// Expects:
//   ./artifacts/<bundle-NAME>/
//
// Env:
//   GH_TOKEN
//   RELEASES_REPO
//   TAG

import { execFileSync } from 'node:child_process';
import {
  readFileSync,
  writeFileSync,
  readdirSync,
  existsSync,
  mkdirSync,
  copyFileSync,
  rmSync,
} from 'node:fs';
import { join, basename } from 'node:path';

const repo = process.env.RELEASES_REPO || 'sigmarift/pitwall-releases';
const tag = process.env.TAG;

if (!tag) {
  throw new Error('TAG is required (e.g. v0.2.0)');
}

const version = tag.replace(/^v/, '');
const notes = process.env.NOTES || `Pitwall ${version}`;
const dryRun = process.env.PITWALL_RELEASE_DRY_RUN === '1';

const gh = (...args) =>
  execFileSync('gh', args, { encoding: 'utf8' }).trim();

const ghOk = (...args) => {
  try {
    execFileSync('gh', args, { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
};

// Updater platform keys.
const PLAT = {
  'bundle-linux': 'linux-x86_64',
  'bundle-windows': 'windows-x86_64',
  'bundle-macos-arm': 'darwin-aarch64',
  'bundle-macos-intel': 'darwin-x86_64',
};

// Architecture-specific macOS updater archive names.
// The archive contents are unchanged, so their Tauri signatures remain valid.
const UPDATER_NAMES = {
  'bundle-macos-arm': 'Pitwall-macos-arm.app.tar.gz',
  'bundle-macos-intel': 'Pitwall-macos-intel.app.tar.gz',
};

// 1. Ensure the releases repository exists and is public.
if (!dryRun && !ghOk('repo', 'view', repo)) {
  gh(
    'repo',
    'create',
    repo,
    '--public',
    '-d',
    'Pitwall release downloads and auto-update manifest',
  );
}

try {
  if (!dryRun && gh('api', `repos/${repo}`, '--jq', '.private') === 'true') {
    gh(
      'repo',
      'edit',
      repo,
      '--visibility',
      'public',
      '--accept-visibility-change-consequences',
    );
  }
} catch {
  // Best effort.
}

if (!dryRun && !ghOk('api', `repos/${repo}/commits`)) {
  const readme = readFileSync('scripts/releases-README.md', 'utf8');
  const b64 = Buffer.from(readme, 'utf8').toString('base64');

  gh(
    'api',
    '-X',
    'PUT',
    `repos/${repo}/contents/README.md`,
    '-f',
    'message=Initialize releases repo',
    '-f',
    `content=${b64}`,
  );
}

// Prepare a clean upload directory.
const uploadDir = '.release-upload';

rmSync(uploadDir, { recursive: true, force: true });
mkdirSync(uploadDir, { recursive: true });

const uploads = new Set();
const uploadSources = new Map();
const platforms = {};

// Stage an asset exactly once.
//
// The same source file can be discovered as both an installer and an updater
// artifact. That is allowed. Different files with the same destination name
// are rejected to prevent accidental overwrites.
function stageUpload(source, uploadName = basename(source)) {
  const existingSource = uploadSources.get(uploadName);

  if (existingSource === source) {
    console.log(`Already prepared: ${uploadName}`);
    return uploadName;
  }

  if (existingSource) {
    throw new Error(
      `Duplicate release asset filename: ${uploadName}\n` +
      `First source: ${existingSource}\n` +
      `Second source: ${source}`,
    );
  }

  const destination = join(uploadDir, uploadName);

  copyFileSync(source, destination);

  uploadSources.set(uploadName, source);
  uploads.add(destination);

  console.log(`Prepared release asset: ${uploadName}`);

  return uploadName;
}

// 4. Walk the downloaded artifacts.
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

  // Collect normal installers.
  for (const file of files) {
    if (
      /\.(AppImage|deb|rpm|dmg|msi)$/.test(file) ||
      /-setup\.exe$/.test(file)
    ) {
      stageUpload(join(full, file));
    }
  }

  if (!plat) {
    continue;
  }

  // Locate the signed updater artifact.
  const sig =
    files.find((file) => /\.AppImage\.tar\.gz\.sig$/.test(file)) ||
    files.find((file) => /\.AppImage\.sig$/.test(file)) ||
    files.find((file) => /\.app\.tar\.gz\.sig$/.test(file)) ||
    files.find((file) => /-setup\.exe\.sig$/.test(file)) ||
    files.find((file) => /\.msi\.zip\.sig$/.test(file)) ||
    files.find((file) => /\.sig$/.test(file));

  if (!sig) {
    console.log(`No signed updater artifact for ${plat} — skipping.`);
    continue;
  }

  const originalArtifact = sig.replace(/\.sig$/, '');
  const originalPath = join(full, originalArtifact);

  if (!existsSync(originalPath)) {
    console.log(
      `Updater artifact ${originalArtifact} missing for ${plat} — skipping.`,
    );
    continue;
  }

  // Rename macOS updater archives to prevent ARM/Intel filename collisions.
  // Other platforms retain their original Tauri-generated filenames.
  const uploadName = UPDATER_NAMES[dir] || originalArtifact;

  stageUpload(originalPath, uploadName);

  // Read the signature generated by Tauri.
  // Renaming the archive does not change its contents or signature.
  const signature = readFileSync(join(full, sig), 'utf8').trim();
  if (!signature) throw new Error(`Empty updater signature for ${plat}`);

  platforms[plat] = {
    signature,
    url: `https://github.com/${repo}/releases/download/${tag}/${uploadName}`,
  };

  console.log(`Registered updater platform: ${plat}`);
}

if (!Object.keys(platforms).length) {
  throw new Error('No signed platform bundles are available to publish.');
}

const existing = !dryRun && ghOk('release', 'view', tag, '--repo', repo);
if (existing) {
  const assets = JSON.parse(gh('release', 'view', tag, '--repo', repo, '--json', 'assets')).assets;
  if (assets.some(({ name }) => name === 'latest.json')) {
    const previous = JSON.parse(gh('release', 'download', tag, '--repo', repo, '--pattern', 'latest.json', '--output', '-'));
    if (previous.version !== version) throw new Error(`Existing manifest does not match ${tag}.`);
    const prefix = `https://github.com/${repo}/releases/download/${tag}/`;
    for (const platform of Object.values(PLAT)) {
      const entry = previous.platforms?.[platform];
      if (!platforms[platform] && entry?.signature && entry.url?.startsWith(prefix)
          && assets.some(({ name }) => name === decodeURIComponent(entry.url.slice(prefix.length)))) {
        platforms[platform] = entry;
      }
    }
  }
}

const missing = Object.values(PLAT).filter((platform) => !platforms[platform]);
if (missing.length) console.log(`Platforms still pending or unavailable: ${missing.join(', ')}`);

// 6. Generate the Tauri v2 updater manifest.
const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms,
};

writeFileSync(
  'latest.json',
  JSON.stringify(manifest, null, 2) + '\n',
);

// Keep a new release private until every installer and updater file is uploaded.
if (!dryRun && !existing) {
  gh('release', 'create', tag, '--repo', repo, '--title', `Pitwall ${version}`, '--notes', notes, '--draft');
}
if (!dryRun) gh(
  'release',
  'upload',
  tag,
  '--repo',
  repo,
  '--clobber',
  ...uploads,
  'latest.json',
);
if (!dryRun && gh('release', 'view', tag, '--repo', repo, '--json', 'isDraft', '--jq', '.isDraft') === 'true') {
  gh('release', 'edit', tag, '--repo', repo, '--draft=false', '--latest');
}

console.log('');
console.log(`${dryRun ? 'Prepared' : 'Published'} Pitwall ${version}`);
console.log(`Repository: ${repo}`);
console.log(`Release: ${tag}`);
console.log(`Platforms: ${Object.keys(platforms).join(', ')}`);
console.log(`Assets uploaded: ${uploads.size + 1}`);
