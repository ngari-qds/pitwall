
// Assemble one cross-platform release from the per-OS build artifacts and publish to the public
// releases repo, with the in-app updater's latest.json.
//
// Run by .github/workflows/release.yml after every OS has built.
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

// Architecture-specific updater archive names.
// The original Tauri signatures remain valid because file contents are unchanged.
const UPDATER_NAMES = {
  'bundle-macos-arm': 'Pitwall-macos-arm.app.tar.gz',
  'bundle-macos-intel': 'Pitwall-macos-intel.app.tar.gz',
};

// 1. Ensure the releases repository exists and is public.
if (!ghOk('repo', 'view', repo)) {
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
  if (gh('api', `repos/${repo}`, '--jq', '.private') === 'true') {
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

if (!ghOk('api', `repos/${repo}/commits`)) {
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

// 2. Create the release if it does not exist.
if (!ghOk('release', 'view', tag, '--repo', repo)) {
  gh(
    'release',
    'create',
    tag,
    '--repo',
    repo,
    '--title',
    `Pitwall ${version}`,
    '--notes',
    notes,
  );
}

// 3. Prepare a clean upload directory.
const uploadDir = '.release-upload';

rmSync(uploadDir, { recursive: true, force: true });
mkdirSync(uploadDir, { recursive: true });

const uploads = new Set();
const uploadNames = new Set();
const platforms = {};

function stageUpload(source, uploadName = basename(source)) {
  if (uploadNames.has(uploadName)) {
    throw new Error(`Duplicate release asset filename: ${uploadName}`);
  }

  const destination = join(uploadDir, uploadName);

  copyFileSync(source, destination);

  uploadNames.add(uploadName);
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

  // Rename the two macOS updater archives to avoid GitHub asset collisions.
  const uploadName =
    UPDATER_NAMES[dir] || originalArtifact;

  stageUpload(originalPath, uploadName);

  // The signature is read from the original file.
  // Renaming the archive does not change its contents or signature.
  const signature = readFileSync(join(full, sig), 'utf8').trim();

  platforms[plat] = {
    signature,
    url: `https://github.com/${repo}/releases/download/${tag}/${uploadName}`,
  };

  console.log(`Registered updater platform: ${plat}`);
}

// 5. Ensure at least one updater platform exists.
if (!Object.keys(platforms).length) {
  throw new Error(
    'No signed updater artifacts found in any build — nothing to publish.',
  );
}

// 6. Build the Tauri v2 updater manifest.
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

// 7. Upload installers, signed updater archives and latest.json.
gh(
  'release',
  'upload',
  tag,
  '--repo',
  repo,
  '--clobber',
  ...uploads,
  'latest.json',
);

console.log('');
console.log(`Published Pitwall ${version}`);
console.log(`Repository: ${repo}`);
console.log(`Release: ${tag}`);
console.log(`Platforms: ${Object.keys(platforms).join(', ')}`);
console.log(`Assets uploaded: ${uploads.size + 1}`);
