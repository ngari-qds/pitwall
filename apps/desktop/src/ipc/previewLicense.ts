import type { Api, IssuedEntry, LicenseStatus, OwnerView } from './types';

/**
 * The browser preview checks no licence, like a build made without a public key. Open the preview
 * with `?license=1` to see the licence screen: any text starting `PITWALL1.` then counts as a
 * licence.
 */
type LicenseApi = Pick<
  Api,
  | 'licenseStatus'
  | 'licenseInstall'
  | 'licenseCanIssue'
  | 'licenseIssue'
  | 'licenseRefresh'
  | 'appUninstall'
  | 'ownerView'
  | 'ownerRevokeLicense'
  | 'ownerRestoreLicense'
  | 'ownerRevokeAccount'
  | 'ownerRestoreAccount'
  | 'ownerPublish'
  | 'ownerCheckinConfig'
  | 'ownerSetCheckin'
  | 'ownerUsers'
>;

export function previewLicense(): LicenseApi {
  const asks = typeof location !== 'undefined' && new URLSearchParams(location.search).get('license') === '1';
  let installed = false;
  const status = (): LicenseStatus => ({
    state: !asks ? 'notRequired' : installed ? 'valid' : 'missing',
    userId: 'PREVIEW01',
    name: installed ? 'Preview' : null,
    licensedUser: null,
    expires: installed ? Math.floor(Date.now() / 1000) + 10 * 86_400 : null,
    message: null,
    licenseId: installed ? 'a1b2c3d4e5f60718' : null,
    reports: asks,
  });
  const now = () => Math.floor(Date.now() / 1000);
  const licences: IssuedEntry[] = [
    { id: 'a1b2c3d4e5f60718', user: 'AB12345', name: 'Jane Doe', issued: now() - 40 * 86_400, expires: now() + 325 * 86_400, license: 'PITWALL1.preview', revoked: null },
    { id: '9f8e7d6c5b4a3921', user: 'CD67890', name: 'Sam Lee', issued: now() - 90 * 86_400, expires: now() + 5 * 86_400, license: 'PITWALL1.preview', revoked: { at: now() - 2 * 86_400, reason: 'shared the licence' } },
  ];
  let accounts: OwnerView['register']['accounts'] = [];
  const view = (): OwnerView => ({ register: { licences, accounts, publishedAt: now() - 3600, unpublished: false }, repo: 'sigmarift/pitwall-releases', publishError: null });
  let checkin: { url: string | null; hasToken: boolean } = { url: null, hasToken: false };
  return {
    async licenseStatus() {
      return status();
    },
    async licenseInstall(text) {
      if (!text.replace(/\s/g, '').startsWith('PITWALL1.')) throw { kind: 'unlicensed', message: 'this is not a Pitwall licence (it should start with PITWALL1.)' };
      installed = true;
      return status();
    },
    async licenseCanIssue() {
      // The preview shows issuing when opened with ?license=1, to see the owner flow.
      return asks;
    },
    async licenseRefresh() {
      return status();
    },
    async appUninstall() {
      return { started: false, message: 'Quit Pitwall, then remove it with your package manager.' };
    },
    async ownerView() {
      return view();
    },
    async ownerRevokeLicense(id, reason) {
      const l = licences.find((x) => x.id === id);
      if (l) l.revoked = { at: now(), reason };
      return view();
    },
    async ownerRestoreLicense(id) {
      const l = licences.find((x) => x.id === id);
      if (l) l.revoked = null;
      return view();
    },
    async ownerRevokeAccount(user, reason) {
      accounts = [...accounts.filter((a) => a.user !== user), { user, at: now(), reason }];
      return view();
    },
    async ownerRestoreAccount(user) {
      accounts = accounts.filter((a) => a.user !== user);
      return view();
    },
    async ownerPublish() {
      return view();
    },
    async ownerCheckinConfig() {
      return checkin;
    },
    async ownerSetCheckin(url, token) {
      checkin = { url, hasToken: checkin.hasToken || !!token };
      return checkin;
    },
    async ownerUsers() {
      return [
        { user: 'AB12345', name: 'Jane Doe', licenseId: 'a1b2c3d4e5f60718', install: 'f00dfeed', version: '0.4.0', os: 'windows', arch: 'x86_64', firstSeen: now() - 30 * 86_400, lastSeen: now() - 1800, expires: now() + 325 * 86_400 },
        { user: 'EF24680', name: 'Old licence', licenseId: null, install: 'c0ffee00', version: '0.3.1', os: 'linux', arch: 'x86_64', firstSeen: now() - 60 * 86_400, lastSeen: now() - 9 * 86_400, expires: null },
      ];
    },
    async licenseIssue(user, name, days) {
      await new Promise((r) => setTimeout(r, 300));
      return { license: `PITWALL1.${btoa(`${user}:${name}`).replace(/=/g, '')}.preview-signature`, user, name, expires: days == null ? null : Math.floor(Date.now() / 1000) + days * 86_400 };
    },
  };
}
