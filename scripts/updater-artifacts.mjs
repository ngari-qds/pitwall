import { closeSync, existsSync, openSync, readFileSync, readSync } from 'node:fs';
import { basename } from 'node:path';

const formats = {
  linux: [
    ['appimage', /\.AppImage$/, '7f454c46'],
    ['deb', /\.deb$/, '213c617263683e0a'],
    ['rpm', /\.rpm$/, 'edabeedb'],
  ],
  windows: [
    ['nsis', /-setup\.exe$/, '4d5a'],
    ['msi', /\.msi$/, 'd0cf11e0a1b11ae1'],
  ],
  darwin: [['app', /\.app\.tar\.gz$/, '1f8b']],
};

export function updaterTargets(platform) {
  const platformFormats = formats[platform.split('-')[0]];
  return [...platformFormats.map(([type]) => `${platform}-${type}`), platform];
}

export function signedUpdaterIdentity(signature) {
  const comment = Buffer.from(signature, 'base64').toString('utf8').split(/\r?\n/)
    .find((line) => line.startsWith('trusted comment:')) ?? '';
  const fields = comment.split('\t');
  const field = (name) => fields.find((value) => value.startsWith(`${name}:`))?.slice(name.length + 1);
  return { file: field('file'), version: field('version') };
}

export function collectUpdaterEntries(platform, files, releaseUrl, version, stage) {
  const platformFormats = formats[platform.split('-')[0]];
  const entries = {};

  for (const [type, pattern, magic] of platformFormats) {
    const matches = files.filter((file) => pattern.test(file) && existsSync(`${file}.sig`));
    if (!matches.length) continue;
    if (matches.length > 1) {
      throw new Error(`Multiple signed ${type} bundles for ${platform}: ${matches.join(', ')}`);
    }
    const [file] = matches;
    const header = Buffer.alloc(magic.length / 2);
    const fd = openSync(file, 'r');
    try {
      if (readSync(fd, header) !== header.length || header.toString('hex') !== magic) {
        throw new Error(`Unexpected ${type} payload format in ${file}.`);
      }
    } finally {
      closeSync(fd);
    }
    const signature = readFileSync(`${file}.sig`, 'utf8').trim();
    const signed = signedUpdaterIdentity(signature);
    if (signed.file !== basename(file) || signed.version !== version) {
      throw new Error(`Updater signature for ${file} must name this file and v${version}.`);
    }
    const name = type === 'app'
      ? `Pitwall-macos-${platform.endsWith('-aarch64') ? 'arm' : 'intel'}.app.tar.gz`
      : basename(file);
    entries[`${platform}-${type}`] = { signature, url: `${releaseUrl}${encodeURIComponent(stage(file, name))}` };
  }

  // Keep the generic compatibility entry when the appropriate exact targets are present.
  const isLinux = platform.startsWith('linux-');
  const preferred = entries[`${platform}-${platformFormats[0][0]}`];
  if (preferred && (!isLinux || Object.keys(entries).length === platformFormats.length)) {
    entries[platform] = preferred;
  }
  return entries;
}
