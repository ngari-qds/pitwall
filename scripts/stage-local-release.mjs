import { copyFileSync, existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { collectUpdaterEntries, signedUpdaterIdentity, updaterTargets } from './updater-artifacts.mjs';

const [bundle, work, repo, version, platform, notes] = process.argv.slice(2);
const releaseUrl = `https://github.com/${repo}/releases/download/v${version}/`;
const installers = /\.(AppImage|deb|rpm|dmg|msi)$|-setup\.exe$/;
const bundleFiles = readdirSync(bundle, { recursive: true, withFileTypes: true }).filter((file) => file.isFile());
const files = bundleFiles
  .filter(({ name }) => installers.test(name)
    && (name.includes(`_${version}_`) || (name.endsWith('.rpm') && name.includes(`-${version}-`))))
  .map((file) => join(file.parentPath, file.name));
// Both macOS builds call their signed updater archive Pitwall.app.tar.gz. Tauri rebuilds it in
// the current app bundle. The signature's embedded version identifies the correct build.
if (platform.startsWith('darwin-')) {
  for (const file of bundleFiles) {
    if (file.name !== 'Pitwall.app.tar.gz.sig') continue;
    const sig = join(file.parentPath, file.name);
    if (signedUpdaterIdentity(readFileSync(sig, 'utf8')).version === version) files.push(sig.slice(0, -4));
  }
}

const uploads = new Map();
function stage(file, name = basename(file)) {
  if (uploads.has(name) && uploads.get(name) !== file) throw new Error(`Duplicate release asset: ${name}`);
  if (!uploads.has(name)) copyFileSync(file, join(work, name));
  uploads.set(name, file);
  return name;
}

const targets = collectUpdaterEntries(platform, files, releaseUrl, version, stage);
const [first] = Object.keys(targets);
if (!first) throw new Error(`No signed updater bundles found for ${platform} v${version} in ${bundle}.`);
for (const file of files.filter((file) => installers.test(file))) stage(file);

const path = join(work, 'latest.json');
const previous = existsSync(path) ? JSON.parse(readFileSync(path, 'utf8').replace(/^\uFEFF/, '')) : {};
if (previous.version && previous.version !== version) throw new Error('Existing updater manifest is for another version.');
const platforms = { ...previous.platforms };
for (const target of updaterTargets(platform)) delete platforms[target];
Object.assign(platforms, targets);
writeFileSync(path, JSON.stringify({ version, notes, pub_date: new Date().toISOString(), platforms }, null, 2) + '\n');
console.log(first);
console.log(decodeURIComponent(targets[first].url.slice(releaseUrl.length)));
